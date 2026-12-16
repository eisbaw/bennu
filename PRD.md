# PRD: Bennu, continuous checkpoint failover for QEMU

Status: v0.1 (experimental, single-host rig). See [MVP checklist](#mvp-checklist), [Decisions](#decisions) and [Open decisions](#open-decisions).
Tentative-vs-Committed: **experimental** (backlog is planned one wave at a time).
Testing and grounding: [TESTING.md](TESTING.md).
Origin: design discussion (ChatGPT share `6b1dba82-ea1c-83ed-b751-3146656ef816`), reviewed 2026-12-12.

## Problem

Remus (Cully et al., NSDI '08) gives transparent high availability by continuously
checkpointing a running VM to a backup host and holding external output until the
backup has the state that produced it. It is tied to Xen.

We want the same property on plain QEMU, across several physical hosts, with
sub-second failover. QEMU can be patched, so CPU state, RAM writes and device I/O
are all observable from the host. No guest agent.

## Goal and success metric

**Metric:** time from physical failure of the primary host to the next successful
reply on an *already-open* client connection.

Not a QMP `cont` timestamp: that misses failure detection, fencing, network
takeover and transport recovery.

**Target:** p99 under one second on a declared workload, with every reply the client
saw acknowledged still present after failover.

Checkpoint frequency and takeover time are independent targets. Checkpoint
frequency drives steady-state reply latency; takeover time is dominated by
detection and fencing.

## Non-goals (v1)

- More than one vCPU.
- VFIO, vhost, shared writable host directories, externally connected serial
  devices. Each adds a memory writer or an output path that needs its own
  checkpoint contract; add them one at a time later.
- Replay-based standbys or replay-encoded deltas.
- Content hashing on the guest write path.
- Pipelining (more than one checkpoint in flight) as the default. PoC-G
  (TASK-0076) keeps it as a setting, `--inflight K`, default 1.
- More than one protected standby. Best-effort archive followers are a later
  addition.
- Zero pause. Brief pauses at the cut are accepted and measured.
- **Disks in the PoCs.** PoC guests are RAM-only: immutable initramfs root, no
  block devices, all state in RAM + device state. Disk replication (and the
  disk parts of the design, pitfalls and stage table) returns after the RAM-only
  PoCs work.
- Adopting prior art as the direction. The project follows this PRD's design;
  COLO, micro-checkpointing, Kemari etc. are mined for mechanisms and traps only
  (see `docs/prior-art.md`).

## Core principle

**The checkpoint is the unit of correctness.** What happens between two checkpoints
does not need to be preserved, only the state at the cut. The primary can locally
squash, skip or re-encode anything the standby has not yet acknowledged.

Consequence: *remember what changed, read its value at the cut.* A dirty bitmap
relative to the standby's last ACK replaces a journal. If the guest writes `P=A`,
`Q=X`, `P=B`, the primary only remembers `{P, Q}` and copies `P=B, Q=X` at the cut.
`P=A` never existed as a record, so there is nothing to compact.

## Invariants

Every design choice and test traces back to one of these.

1. **Output commit.** While the primary is protected, no packet leaves it,
   and no disk write is acknowledged to the guest in a way a client can
   observe, before a standby has committed a checkpoint covering the state
   that produced it. A primary that lost its standby may serve on
   unprotected, but only under a witness term past that standby's
   (decision 15), and **no standby whose generation predates released
   output is ever promoted**: its claims carry the old term and are
   refused.
2. **Consistent cut.** RAM, CPU, device and disk state in a checkpoint come from
   one boundary.
3. **Atomic publication.** A standby always holds one complete promotable
   generation. Incoming data is staged separately and published all-or-nothing.
   Crash at any point during receive or apply leaves either the old or the new
   generation, never a mix.
4. **Single authority.** At most one host can emit guest traffic or write
   protected storage at any time. Enforced by fencing, not by heartbeat loss alone.
5. **Squash equivalence.** `apply(C₀, D₀₂) == C₂`, compared over *all* RAM,
   CPU/device state and logical disk, not only pages the tracker marked dirty
   (that would hide exactly the missed-write bugs we care about).
6. **Lineage.** Checkpoints are immutable, have one parent and carry a leadership
   term. A standby reports its committed checkpoint ID on reconnect. A former
   primary can never overwrite the promoted lineage; it rejoins from a verified
   common ancestor or a new seed.

## Design

### Roles

- **Primary**: runs the guest, seals checkpoints, sends them, gates output.
- **Standby**: same machine and CPU model. A resident QEMU, started before any
  failure (`-S -incoming defer`, `announce-rounds 0`): vCPUs never run, NIC
  silent, timers and I/O callbacks inert. Guest RAM is a shared
  `memory-backend-file` that a receiver outside QEMU keeps at the last
  committed generation; the device state is kept as a blob and loaded once,
  at promotion. Promotion needs no boot and no fetch (decision 12).
- **Witness / supervisor**: external. Replica selection, promotion decisions,
  fencing. Capture and device handling stay inside QEMU on the primary.
- **Node agent** (`bennu-rig node --config FILE`, `node.rs`, TASK-0137):
  one per host, from one plain-text config. It takes its role from the
  witness's lease (primary only if configured so and the lease names it),
  starts QEMU, adds the output gate, and runs the supervisor or the
  receiver as its child; a receiver that must resync (exit 3) is replaced
  by a fresh standby, a supervisor that lost the lease (exit 4) makes the
  node a standby, and a receiver that promoted (the witness granted the
  node the next term) makes it the primary of that term: a supervisor
  `--start sole` on the promoted QEMU serves unprotected and seeds the
  first standby that answers, such as the old primary's node come back
  (TASK-0138, re-protection after a failover). A supervisor serves only as the witness's holder of
  its term (else exit 4 before it touches QEMU), a booting primary's gate
  holds unless the lease names its node, and a receiver refuses a store
  with an earlier receiver's records (MPED review C3, C4; the node gives
  each standby a fresh all-zero RAM file, the receiver does not, since
  the parked delta rejoin keeps the old one). Anything else ends the node, after it stopped its
  children: restarting it is the host's job (`bennu-node.service`,
  `Restart=on-failure` after 5 s; TASK-0139). A node boots a fresh guest
  only once (`<dir>/node-<name>.booted`, synced before QEMU starts): one
  that restarts comes back a standby even while the lease still names it,
  its guest having died with it, and the standby that holds the state
  takes over through the witness (TASK-0176, `failover-restart-now`:
  restarted at once with the standby cut off from the witness, red with
  the record ignored, `-fresh-boot`). Booting a fresh guest again, once
  both nodes lost it, is an operator step: move the record away. The node's evidence
  logs, and its children's, are bounded and best effort (`logs bounded`,
  TASK-0164: rotated at 32 MiB, one older copy; a failed write is
  reported on stderr and dropped, so a full file system costs evidence,
  not service), where rig-driven runs keep every line and fail on a lost
  one; no decision reads a log. The fence journeys
  start both nodes through it (`nodes.rs` writes the configs); the PoC
  oracle journeys and the parked delta rejoin keep the rig's own assembly.

### Staged implementation

Each stage moves on only when its measurements say so.

| Stage | Capture | Exit criterion to next stage |
|---|---|---|
| 1. Full checkpoint | Pause, capture whole machine against a matching private disk generation, resume. No dirty tracking. | End-to-end failover test passes. Bandwidth or pause time too high for target workload. |
| 2. Cumulative dirty bitmap | Track dirty RAM pages and fixed-size disk blocks since last ACK. At the cut: park vCPUs, drain I/O, copy marked values + CPU/device state into one immutable batch, swap to a clean bitmap, resume. | Pause time per dirty MiB too high for target reply latency. |
| 3. Concurrent capture | Copy dirty pages while the guest runs (first-write preservation). Only if stage 2 measurements demand it. | — |

**Measured in wave 1.** Stage 1 (PoC-A, stock QEMU) and a RAM-only stage 2
(PoC-A2 by page compare, PoC-C with the fork's dirty bitmap, PoC-D adding cut
policies) all pass the acceptance journey on the local rig. p50, 128 MiB
guest, 1 vCPU, loaded dev host, few runs each:

| | A: full | A2: page diff | C: fork cut | D: output policy |
|---|---|---|---|---|
| Pause per cut | 72 ms | 11.5 ms | 12.9 ms | 6.7 ms |
| Bytes per cut | 22 MB | 0.52 MB | 0.39 MB | 0.40 MB |
| Packet hold | 204 ms | 40 ms | 40 ms | 11–16 ms |
| Kill to next reply | 1.58 s | ~0.25 s | ~0.25 s | ~0.25 s |

- A: the pause is QEMU saving all RAM; failover is starting the standby QEMU
  (0.93 s) plus a client retransmit whose timeout the long hold inflated.
- A2: ships changed pages only; the resident standby promotes in about 11 ms
  (redo 2.3 + device load 8).
- C: the dirty bitmap replaces the compare. The pause is a fixed device save
  (3–4.4 ms) plus about 4.5 µs per dirty page; no O(RAM) step is left.
- D: cutting on output and a netlink gate driver (0.4 ms per epoch instead of
  8–14 ms of `tc` spawns) shorten the hold.
- What remains of failover is the client's TCP retransmit at its 200 ms floor.
  The rig promotes right after the kill: detection and fencing are not in
  these numbers.

Nothing measured asks for stage 3: the pause is bounded by the device save,
not by copying. Scale (TASK-0115, kv): the pause grew about 2 ms per GiB
of guest RAM (20-25 ms p50 at 8 GiB), almost all of it the cut's O(RAM)
scan of the dirty snapshot, not the dirty sync or the copy. Since the
cut walks the snapshot a word at a time (TASK-0122) scan+copy is
0.9-1.0 ms at 8 GiB (was 16-18) and the 8 GiB pause 8.9-11.7 ms p50
against 7.0-9.2 at 128 MiB; what still grows with RAM is the dirty sync
(about 1 ms at 8 GiB). 2-4 vCPUs overlap the 1-vCPU ranges.
Since TASK-0082 (the QMP monitor parses whole reads; virtio saves queue
state only up to the last used queue, a stream-format change) the
128 MiB, 1-vCPU pause is 2.7-7.0 ms p50 (was 6.8-15.5 at a similar host load);
at 4 vCPUs 4.4-7.5 ms, held up by the per-vCPU `run_on_cpu` handoffs.
The seed no longer has to stop the guest (TASK-0127, `--live-seed N`):
passes over RAM while it runs (`x-bennu-seed-pass` clears the dirty
bitmap; the supervisor reads the pages, skipping the RAM file's holes,
and the standby writes them straight into its file, which holds no
generation yet), then the first cut ships what the last pass left. At
8 GiB the first protected cut pauses 3.8-16.4 ms instead of 7.9-10.5 s,
and the whole seed takes about 1 s instead of 8.6-11.4. A setting, not
the default. N is a cap (TASK-0155): passes go on until one is small
(256 pages), stops shrinking (the guest's hot set) or reaches N; the
first cut then carries 0-24 pages at 1 Gbit and 290-1100 at 100 Mbit,
and pauses 4-22 ms either way.
A fenced old primary can rejoin as the new primary's standby by delta
(TASK-0116): its RAM differs from the promoted generation only in the
pages it dirtied since its last cut plus what that cut carried
(falsifier held in every run); the new primary tracks from promotion on
and ships the union. At 8 GiB re-protection takes 1.4-1.6 s against
2.0-2.3 s with a full live seed, most of it starting the standby QEMU;
the rejoined standby passed the RAM oracle and a second failover. One
batch in flight only; not after pre-ship rounds.
A QEMU that already cut can seed a new standby (TASK-0134):
`x-bennu-restart` forgets the old session (non-shared blocks shipped,
last cut, pre-ship countdown) and marks every page dirty, so the next
seed pass or cut carries all of RAM; the output queue's epochs go on and
the new session's first batch is the queue's filling epoch with parent 0.
Every supervisor session starts with it (0.2 ms at 128 MiB) except a
delta rejoin. RAM oracle equal at the re-seed's first cut; without the
restart the new standby lacks every page not dirtied since the old
session's last cut (`poc-c-reseed-*`).

### Stage 2 protocol (one protected standby)

| Event | Primary |
|---|---|
| Guest runs | Set a bit per modified RAM page or disk block. Repeated writes cost nothing extra. |
| Cut (trigger: decision 8) | Park vCPUs, drain device I/O, close packet epoch `E`. Save CPU/device state to memory, *then* the final dirty sync (device save can dirty RAM). Copy marked pages + device state into batch `E`, clear the bitmap. Resume. |
| Batch `E` in flight | Send asynchronously. New writes accumulate in the active bitmap. No new cut while the sender is busy (PoC-G setting: up to K batches in flight; no cut while K are, so later output gathers in the filling epoch). |
| Standby ACKs `E` | Release packets through `E` in order. Retire the batch. |
| Transfer interrupted | Keep the batch and retry. On reconnect the standby reports its committed ID. |

Standby: receive the batch whole, verify lengths, checksum and parent, commit
it as a redo record, ACK, then apply its pages to the standby RAM file
(decision 2). Apply is an idempotent redo, so a crash mid-apply is finished at
promotion, never left mixed. The words stored, committed, acked, applied and
released name these states exactly as `acceptance/FORMATS.md` "Vocabulary"
defines them: an ack means committed, not applied.

Promotion: discard incomplete staging, redo the newest committed batch,
acquire exclusive authority (fence), load the device state, announce the
guest's MAC, start vCPUs.

Disk: private disk only, fixed-size blocks. A small overwrite may send a whole
block; accepted for v1 in exchange for no extent-splitting logic.

Network: egress queue in QEMU before TAP, ordered, tagged by epoch, bounded.
When replication stalls, drop rather than grow without bound (owner
decision, TASK-0061): `filter-bennu` (PoC-E, decision 14) tail-drops a
frame that would take its held bytes above `max-held-bytes` (default
4 MiB) and counts it in `x-bennu-queue`. A dropped frame never leaves, so
output commit holds; the guest's transport retransmits (guests are
expected to run WireGuard, so every frame is UDP to the host and the
inner TCP recovers). Not `sent_cb` backpressure: no net.c change, no
lossless pause of the guest's NIC. The stock-QEMU PoCs (A, A2) still gate
with `sch_plug` on the node uplink.

Output commit starts at the first protected cut (TASK-0135). Until a
standby has committed generation 1 there is nothing to fail over to, so
holding output buys nothing: the rig adds `filter-bennu` switched off,
and the supervisor switches it on (`qom-set status on`, logged `hold`)
just before its first cut. The guest's output flows through the seed,
live or stopped, at first protection and at every re-protection after a
failover. Frames of epoch 1 emitted before `hold` are unprotected by
design; the gate oracle excuses only those (`acceptance/FORMATS.md`,
"Unprotected frames"), and a queue switched on one cut late is
`early-frame` (`poc-c-late-hold`).

### Deferred and rejected alternatives

Kept so they are not re-proposed without new evidence.

| Alternative | Status | Reason |
|---|---|---|
| First-write barrier (TCG soft-TLB or userfaultfd write-protect) with per-page ownership handoff between copier, vCPU and DMA | Deferred to stage 3 | Only needed to copy while the guest runs. Brings page races and DMA arbitration. |
| Restoring in-flight disk reads across a cut (bounce buffers, rr §2.3.1 style) | Deferred to stage 3 | Stage 1–2 drain I/O at the cut instead. If revived, the used-ring update and interrupt must go through the same barrier as the payload. |
| Replay segments (rr-style event log) as a delta encoding | Deferred; archive followers only | Can be far smaller than state deltas, but the standby must re-execute before takeover. Events can't be squashed by key the way state can. |
| Per-store journal / git-style commit graph of writes | Rejected | The dirty bitmap gives the squashed result for free. The graph idea survives only as checkpoint lineage (invariant 6). |
| Content hashing on the write path | Rejected | Use page indices and generations. Hash sealed batches in the sender if integrity or dedup is wanted. |
| Byte-exact disk extents with zero/discard composition | Rejected for v1 | Fixed blocks are simpler. |
| Full checkpoint per cut (stage 1 as the protocol) | Superseded (PoC-A) | 72 ms pause and 22 MB per cut; kept only as a reference PoC. |
| Starting the standby QEMU at promotion | Rejected (PoC-A) | 0.93 s of a 1.58 s failover. A resident standby removes it. |
| Finding changes by comparing all RAM with a shadow | Superseded (PoC-A2 → C) | O(touched RAM) per cut and a second copy of RAM on the primary. Kept as a debug cross-check of the dirty bitmap. |
| In-QEMU receiver that loads every checkpoint (COLO receive path, PoC-B) | Not built; not needed | The outside-QEMU receiver costs ~5 ms per 0.4 MB batch and promotion ~11 ms. Revisit only if ACK must mean "loaded in QEMU" or receiver throughput bounds the hold. COLO's secondary also restarts vCPUs after every load (code reading, untested). |
| Cut policy "when it makes sense" (cut when the previous batch is ACKed) | Rejected (PoC-D) | Without pipelining it cuts back to back: 2–2.5x periodic's bandwidth on an idle guest; the dirty-volume arm never decides. |
| Cut policy "on idle" | Not the default (PoC-D) | Needs a host-side idle heuristic (vCPU thread schedstat) and holds no less than periodic. |
| `tc` process per gate operation | Superseded (PoC-D) | 8–14 ms per epoch; a persistent netlink socket does it in 0.4 ms. |
| QEMU `filter-buffer` as the output gate | Rejected | Releases on a guest clock that stops while paused, flushes post-cut packets, has no epochs, drops packets (`docs/prior-art.md`). |

## Test methodology

Tests come before the implementation and are versioned separately from it.

**Rig first.** Two physical data hosts with remote power control, a separate
witness, an independent client host, and the ability to partition individual
links (replication only, client only, witness only).

**Reference workload.** Client holds one TCP connection and issues numbered
transactions; the guest stores each one before replying (in RAM for the
RAM-only PoCs; `fsync` to disk once disks are back in scope). After failover:
the connection resumes and every acknowledged transaction ID exists in the
promoted guest's data, as reported by querying the promoted guest.

**The rig must catch planted bugs.** Before trusting a green result, show that
each of these fails a test:

| Planted bug | What must detect it |
|---|---|
| Reply released before standby commit | Cut at that point; promoted disk lacks the acknowledged transaction. |
| DMA write bypasses dirty tracking | Restored RAM differs from a reference checkpoint even though the guest boots. |
| Promotion on heartbeat loss without fencing | Partition only the replication link, keep both client paths up; test observes two hosts emitting. On the rig (TASK-0066) this needs an ack in flight: `fence-delayed-ack-no-fence` gives FAIL two-emitters. |

**Oracles.**
- Full-state comparison: restore any retained checkpoint in a separate QEMU and
  compare all RAM, CPU/device state and logical disk against an independent
  capture at the same boundary.
- QEMU record/replay (TCG, test-only): run the same guest scenario under TCG with
  the checkpoint path, replay from a known start to the same ordered event
  boundary and compare. Useful for finding missed writes in device paths shared
  with KVM.

**Fault injection points.** Every record boundary in transfer; mid-apply on the
standby; around write completion, flush, publication, ACK and packet release.
Partition scenarios: replication only, witness loss, delayed ACKs, old primary
returning after promotion.

## Development and test workflow

### Source layout

- **QEMU fork as a git submodule** of this repo, on a project branch off a pinned
  upstream release. `just qemu-nix` builds the commit recorded in this repo;
  the default dev build (`QEMU_BIN`) tests whatever is checked out in `qemu/`.
  The commit gate must therefore rebuild and check that `qemu/` matches the
  gitlink being committed (TASK-0004).
- Build features are deliberately minimal (`--without-default-features`): no
  vhost-net (one fewer RAM writer outside KVM's dirty log), no `qemu-img`, no
  zstd. Fine for RAM-only PoCs; revisit when disks return.
- This repo holds everything else: flake, Justfile, supervisor/witness, test
  harness, rig scripts, guest image definition.
- QEMU changes are kept as a clean, rebasable commit series on the fork branch,
  so they can be reviewed and, if ever wanted, sent upstream.
- Two QEMU builds from the same configure flags: an incremental out-of-tree
  meson/ninja build for development (`just qemu-build`), and `nix build
  .#qemu-rig` (`just qemu-nix`, recorded commit only) for parity. Both have
  the rig's plants (`--enable-bennu-plants`); `.#qemu`, in the shipping
  package `.#bennu`, has none (TASK-0162).
  Recipes pick the binary via `QEMU_BIN`, defaulting to the dev build.
  QEMU's meson subprojects are not in the git tree and are pre-fetched by Nix
  so the sandboxed build needs no network. The derivation is `nix/qemu.nix`;
  its configure flags and subprojects reach `just qemu-build` through the dev
  shell, so both builds share one definition.
- The fork is published as `qemu-bennu.git` beside this repo on its host.
  `.gitmodules` uses the relative URL `../qemu-bennu.git`, resolved against
  this repo's `origin`, so a clone initialises it with `git submodule update
  --init` and a clean-checkout Nix build fetches the recorded commit from
  there. A fork commit must be pushed to `qemu-bennu.git` before this repo
  records it; otherwise a clean checkout cannot build.
- Lab hosts get QEMU as a built Nix closure (`nix copy`), not by cloning the
  fork.

### Two rigs

- **Local rig (default, gates commits).** One Linux machine with KVM. The whole
  rig runs under one unprivileged holder process (`unshare` with user, mount,
  PID and network namespaces, `--kill-child`); the rig's processes live in
  its PID namespace, so killing the holder tears everything down and
  concurrent runs cannot collide. Primary, standby, witness and client have
  their own network namespaces, anonymous and each held by one process
  (`/run/netns` does not exist on NixOS, so `ip netns add` is not used).
  Client traffic goes through a **switch namespace** with a bridge per
  segment (client, replication, witness), so the guest keeps one IP and MAC
  whether it runs on the primary or the standby. Each link (replication,
  witness, primary uplink, standby uplink) can be cut on its own at the
  switch, as a `tc` drop on the switch-side port; `tc netem` (on both veth
  ends) adds delay and loss. Per-link packet capture on the switch, in front
  of the cut, shows which node emitted what, even while its links are cut.
  "Pull the power" is cutting every link of the primary, then `SIGKILL` of
  its QEMU. Built entirely from the flake; needs no extra hardware. Fails
  loudly if `/dev/kvm` or user namespaces are unavailable; never skips and
  passes. Code: `crates/bennu-rig`; `just e2e` runs `bennu-rig selftest`.
- **Physical lab (milestones, nightly).** Two data hosts with remote power
  control, a witness and a client host. The only place where fencing latency,
  real network takeover and real power loss are measured. The local rig cannot
  prove the sub-second target; the lab can. Lab requirements live here; the
  concrete inventory (hosts, BMC addresses) lives in `lab/`, not in the PRD.

### Test layers

| Layer | Scope | Runs | Recipe |
|---|---|---|---|
| Unit | Bitmap, batch framing, delta apply, lineage/term rules | Every commit | `just test` |
| Single-host integration | Seal, restore in a second QEMU, full-state comparison; planted-bug checks for DMA bypass | Every commit | `just test` |
| Simulated failover | Local rig: reference workload, SIGKILL and link-cut scenarios, crash-point sweep | Every commit (blocks) | `just e2e` |
| Lab | Physical power pull, fencing, network takeover, latency distributions | Nightly / per milestone | `just lab-*` |
| Replay oracle | TCG record/replay comparison of device paths | Nightly | `just replay-check` |

Recipe names are indicative; the Justfile is the authority once it exists.

### Fault injection

- **Named crash points** compiled into the patched QEMU (e.g. after receiving
  record N, mid-apply, before/after publish, before/after ACK, during packet
  release). Disabled by default; enabled per run through QMP or an environment
  variable. A test names a crash point and a count, not a timing guess.
- Network faults come from namespace link control and `tc`, scripted by the
  harness, never by hand.
- Faults are **event-triggered** (e.g. "kill after the k-th acknowledgement",
  "cut link after record n"), never placed by wall-clock time. One
  exception heals, not places: a drawn witness flap is restored on its
  ack or after 200 ms cut, whichever comes first, since a primary whose
  acks are slow reads the lease before each release and would hold the
  very reply the restore waits for (TASK-0175, `witness-flap-heals`).
- Every run is driven by a **seed** that fixes workload, crash point and link
  schedule. Seed → schedule is a pure, unit-tested function. Reproducible means
  the same seed gives the same verdict and failure class on the local rig.

### Failure artifacts

A failing run saves, in one directory: seed, crash point, QEMU commit, checkpoint
IDs and terms on each side, the client's acknowledged-transaction log, and a RAM
/ device / disk diff against the oracle. Anyone (human or Ralph loop) must be
able to reproduce and debug from that directory alone.

### Backlog vs `hyp`

- **Backlog** (`backlog` CLI, `backlog/`) holds *tasks*: work with a clear
  outcome and acceptance criteria.
- **[`hyp`](https://github.com/eisbaw/hyp)** (records under `hyp/`) holds
  *tentative* material: hypotheses, unconfirmed observations, suspected bugs and
  in-progress debugging. Each hypothesis gets a falsification criterion before
  work starts; judgments cite evidence. A spike's question is recorded as a
  hypothesis; the spike's backlog task links to it and closes when the
  hypothesis is assessed.
- A `hyp` entry becomes a backlog task only once it is confirmed and there is
  concrete work to do. Don't create backlog tasks for "investigate why X
  sometimes happens" while it is still a guess.

### Commit gate

`just e2e` runs `just test` and adds simulated failover; it must pass before
every commit, and runs outside the Nix sandbox (it needs `/dev/kvm` and
namespaces). `just lint` does not block commits (decision 11) and
`just e2e` does not run it. `nix flake check` covers lint and unit tests
only. Lab results gate milestones, not commits. Acceptance tests live in
`acceptance/` and are changed in their own commits, so a fix cannot quietly
weaken the test that caught the bug; `just lint` flags a commit that mixes
`acceptance/` with other paths.

## Metrics (collected from day one)

- Pause duration at the cut, and pause time per dirty MiB.
- I/O drain time, p99.
- Packet hold time (steady-state reply latency added).
- Bytes per committed checkpoint.
- Failure-to-next-reply, distribution not just mean.
- Fencing time on the real hardware, measured on its own.

## Pitfalls

- **Device DMA** writes guest RAM without a CPU store; it must be tracked or
  drained at the cut. Undetected VFIO DMA has corrupted QEMU snapshots before.
- **In-flight disk reads at the cut**: payload pages, virtqueue used ring and
  pending interrupt must agree with the captured device state.
- **Fencing slower than the budget.** If the only reliable fence is a BMC power
  cycle taking seconds, sub-second failover is impossible regardless of capture
  speed. Measure this first.
- **Split-brain on replication-only partition.** A witness vote alone is not
  enough if an isolated old primary can still send packets.
- **Unbounded output buffering** under overload. Bounded by tail drop in
  `filter-bennu` (TASK-0061); recovery then costs the guest the TCP
  retransmissions lost during the stall, recovery at the first one that
  falls after it (measured 110 ms to 2.0 s after a 2 s stall: RTO
  backoff). Drops also happen while the first checkpoint ships.
- **ACK durability is primary-loss only.** Simultaneous power loss of both hosts
  can lose acknowledged state. Users of the system must be told this.
- **Standby side effects.** Timers, I/O callbacks or a connected NIC on the paused
  standby can diverge or clobber state. A stock QEMU announces the guest's MAC
  when an incoming load ends, even while paused: the standby runs with
  `announce-rounds 0` and sends `announce-self` at promotion.
- **QEMU migration-path traps** (v11.1.4): `migrate-incoming` works once per
  process, so a resident standby loads device state only at promotion; `cont`
  is refused until the runstate is `postmigrate`, not just "completed"; the
  default `max-bandwidth` throttles even a stopped save; `x-ignore-shared`
  must match on both sides; a device-state load writes one guest page
  (kvmclock), so compare standby RAM before the load; kvmclock hides pauses
  from the guest, so time them from the host; saving a loaded VM before it
  ever ran re-read kvmclock from KVM and set that clock at `cont` (fixed in
  the fork, TASK-0047).
- **KVM dirty logging misses some writers.** Device writes through mapped buffers
  and processor-side dirty state (dirty ring needs a vCPU exit to flush) must be
  covered at the cut, or the checkpoint silently loses pages. The full-RAM
  comparison oracle exists to catch this. Measured (TASK-0017): the KVM bitmap
  read through QEMU's migration bitmap missed no page for CPU stores and
  virtio-net receive, 1 vCPU, dirty ring off, low dirty rate. Measured
  (TASK-0115): an SMP guest writing from every vCPU (kv plus a page writer
  per vCPU), up to 8 GiB and 4 vCPUs, and the dirty ring at 1 and 4 vCPUs:
  the per-cut cross-check missed no page and the RAM oracle was equal. Other
  writers (DMA beyond virtio-net) are untested.
- **Dirty bits are state too.** The fork's cut clears the bitmap before it
  writes the batch, so a failed cut must mark those pages dirty again (it
  does; the supervisor retries the cut once: in the same stopped window
  after its own `stop`, or, since a failed fused cut resumes the guest it
  stopped, after `query-status` says whether something else stopped it,
  TASK-0166).
  A stock `migrate` on the same QEMU stops global dirty tracking once the
  guest runs again and silently blinds later cuts; the fork refuses it
  while it tracks (TASK-0046). A cross-check shadow must move only with
  sealed batches, or it forgets what a failed cut lost.
- **Non-shared RAM blocks** (BIOS, option ROMs, ACPI blobs) are not in the
  shared RAM file, and an `-incoming` standby leaves the ROMs zero (QEMU
  expects the stream to fill them), so a promoted guest that reboots
  finds no BIOS. The seed ships them by block name; the standby loads
  them before its device state (TASK-0045). A guest reset rewrites them
  (with the same bytes, measured): the cut that finds one dirty ships
  them all again, and the standby replaces its copy (TASK-0056; before,
  that cut failed and a guest reboot ended protection).
- **Reset after an `announce-rounds 0` load** crashed stock virtio-net
  (`timer_del` of the freed announce timer); fixed in the fork
  (TASK-0045).
- **A netfilter's `queue=` is from the netdev's side**: guest output is
  what the tap netdev *receives*, so the output gate attaches with
  `queue=rx`; `queue=tx` would gate the client's traffic to the guest.
  Filters on the rx side run tail to head: the emitter dump is added
  first, the queue with `position=head`. `filter-dump` stamps with the
  guest clock unless `x-host-clock` (fork).
- **`sch_plug` as a gate**: it tracks one epoch only (a second block before
  release breaks the boundary), drops above its byte limit, and the block must
  land while the guest is stopped. A stats read needs a netlink dump; a plain
  `RTM_GETQDISC` on the root gets no reply.
- **Failover comes in TCP retransmit steps.** After promotion the next reply
  waits for the client's retransmit (200 ms floor, doubling); a long packet
  hold inflates that timeout. Hold time is a failover input, not only
  steady-state latency. PoC-J's packet journal removes the wait (see
  "Packet journal" below); the replay and re-emission are a second emitter
  unless they follow the fence.
- **Flakes and submodules.** Flakes ignore submodule contents unless told
  otherwise (`inputs.self.submodules = true`, Nix 2.27+). Verified on Nix
  2.34.8; which QEMU source `nix build .#qemu` sees depends on whether a
  tracked file *outside* `qemu/` is dirty (Nix's status check skips the
  submodule, so `qemu/` edits, a moved `qemu/` HEAD or a staged gitlink do
  not count):
  - Something outside `qemu/` dirty: Nix copies `qemu/`'s working tree.
    Dirty edits and staged new files are included; untracked and gitignored
    files are silently dropped; a moved HEAD is built as is. An
    uninitialised `qemu/` fails with "Failed to fetch git repository
    …/qemu".
  - Otherwise: Nix fetches the commit recorded in HEAD from the
    `.gitmodules` URL and silently ignores `qemu/`'s checkout, including
    uncommitted edits. The URL is the fork's (`../qemu-bennu.git`), not
    upstream's, which lacks the fork branch; a commit not yet pushed there
    fails with "Failed to fetch git repository".
  - Nix recurses into nested submodules and fails on any that is not checked
    out, so the `bennu` branch drops QEMU's `roms/*` and `libvirt-ci`
    gitlinks.
  Hence `just qemu-nix` refuses unless `qemu/` is clean and at the commit
  recorded in HEAD, where both cases build the same source; uncommitted
  QEMU work goes through `just qemu-build`. The flake asserts `qemu/` is
  populated (reachable via `path:` flake refs), `just qemu-check` fails on
  an uninitialised submodule. `just qemu-describe` describes the `qemu/`
  *source tree*, not the binary in use; run artifacts record the binary's
  own identity (`"$QEMU_BIN" --version` and `readlink -f "$QEMU_BIN"`).
- **QEMU git tree vs tarball.** Meson subprojects (`subprojects/*.wrap`) are
  fetched at configure time and are absent from a git checkout; the Nix
  sandbox has no network. They must be pre-fetched.
- **SIGKILL is not power loss for disk.** After a QEMU SIGKILL, writes in the
  host page cache survive. The local rig never judges survival by reading a
  killed primary's disk; only the promoted node's disk counts.
- **Local rig is not the lab.** Namespaces on one kernel share a clock and never
  lose power for real; passing `just e2e` says nothing about fencing latency or
  real takeover time.
- **Slow sender** raises reply latency, not correctness risk. Squashing helps a
  lagging archive, not a reply already promised to a client.

## Decisions

1. **KVM on the primary; TCG only in tests.** Stages 1–2 need dirty tracking plus
   copy at the cut, which KVM dirty logging provides at near-native speed. TCG was
   proposed to intercept every guest store for first-write preservation, which is
   deferred to stage 3. TCG record/replay stays as a test oracle. If stage 3 is
   ever needed, its capture engine on KVM is userfaultfd write-protect.
   Dirty tracking is the KVM dirty bitmap (manual protect) read through
   QEMU's migration bitmap, which also holds QEMU's own DMA writes; the dirty
   ring stays off (TASK-0017, PoC-C).
2. **ACK means "survives primary loss"**: the batch is staged whole,
   checked against its parent, and committed as a redo record in the
   standby's memory (tmpfs). It is applied to the standby RAM file after
   the ACK, before the next batch is read; a promotion that finds the
   apply unfinished redoes the record, as it always did (TASK-0080; until
   then the ACK also waited for the apply). The device state in it is
   kept, not loaded, until promotion. Loading
   each checkpoint inside QEMU is not required (PoC-B not needed).
   Since TASK-0146 a receiver promoted by its own detector (the shipping
   path) keeps the record in its process memory instead of a tmpfs file
   (create, fsync, rename per batch: 0.25-0.33 ms of txn and kv hold,
   2.3 ms of the writer's), and its promotion skips the redo once the
   apply finished (TASK-0170: 1-10 ms). A receiver that dies loses the
   standby, as its host's loss would; crash points, the archive and
   rig-driven promotions keep the file commit.
   Simultaneous power loss of both hosts can lose acknowledged state, as in
   Cully et al. Persisting before ACK is out of scope for v1.
3. **Guest: x86-64 on `q35`.** A versioned machine type (`pc-q35-X.Y`, not the
   `q35` alias), a named `-cpu` model (not `host`), `-nodefaults` with an
   explicit device list (virtio-net, serial; no block devices in the PoCs); all
   pinned in TASK-0003/0004. Pinned: QEMU `v11.1.4` (upstream
   `d82d183997549b1c62836a19621dad1cb48fbaf5`, the latest stable release when
   pinned; 11.2 was at rc4), machine `pc-q35-11.1`, `-cpu IvyBridge-v2`. The
   CPU model is versioned, like the machine type, so its feature set cannot
   drift. It is the newest named Intel model the dev host (Xeon E5-2697 v2,
   Ivy Bridge EP) runs with `enforce` under KVM; `Haswell-v1` fails there (no
   AVX2/FMA/BMI). Primary and standby must both support the model, so lab
   CPUs may force a lower one; revisit when the lab is chosen. Guest is a
   small kernel + static init on an immutable initramfs, RAM kept small
   (128–256 MiB) since checkpoint cost scales with it. The workload keeps
   acknowledged records in RAM and answers an ID query.
4. **Tooling: Nix flakes and a Justfile.** `flake.nix` / `flake.lock` pin
   nixpkgs, the patched QEMU build, the guest image and all test tooling, so
   every host and the test rig run identical bits. Common commands (build,
   lint, test, e2e, rig setup) are Justfile recipes run inside the flake's dev
   shell.
5. **QEMU lives in a git submodule** (a fork branch). See
   [Development and test workflow](#development-and-test-workflow).
6. **Commits are gated by the single-host namespace rig** (`just e2e`); the
   physical lab gates milestones and runs nightly.
7. **Rust for everything outside the QEMU patches**: guest transaction server,
   client, acceptance checker, rig driver and oracle tooling. Exception: QEMU's
   own `scripts/analyze-migration.py` is reused for parsing the migration
   stream rather than rewritten.
8. **Cut on external observation by default**: cut only when output is
   waiting at the gate. If nothing has been observed externally, no client
   depends on the state, so no commit is needed (Kemari used this trigger).
   Every output path counts (network now; disk and serial later), every
   frame included (bare TCP ACKs too), or correctness breaks silently. The
   trigger is the gate's first held packet of an epoch
   (`X_BENNU_OUTPUT_HELD`, decision 14; the `sch_plug` backlog for the
   stock-migrate PoCs), with a stall watchdog that fails loudly if held
   output is never cut. Measured against periodic (TASK-0020,
   hyp H-51135aef): transaction hold 11–16 ms vs 38–39, nothing shipped
   while the guest is silent, 1.2–1.4x periodic's bandwidth under a RAM-heavy
   writer, about one cut per transaction. Periodic stays a setting; see the
   rejected table for the other two.
   **Default since TASK-0049: output-bg**, output plus a background cut
   1 s after the last cut while nothing is held (hyp H-307f6072, by a
   rule registered before measuring). Under plain output the first reply
   after a silence pays the whole dirty set at once: 442 ms p50 after
   16 s of a writer that walks 32 MiB (8388 pages), flat for a fixed
   working set (H-b774ded2). output-bg cuts that to 175 ms and ships
   about the dirty rate while silent (0.23–0.35 MB/s for an idle guest,
   4.5 MB/s for the 4 MiB set). It costs up to one in-flight background
   batch on the first reply when the dirty set does not grow (fixed set,
   T=4 s: 134 vs 62 ms p50). Plain output stays a setting; runs that need
   no cut while the guest is quiet (crash points) pin it, and runs that
   need cuts while the guest is quiet (oracle runs, kill-mid-ship) pin
   periodic.
9. **Prior art is input, not direction** (see Non-goals).
10. **Lab hardware waits** until two local QEMUs fail over correctly on the
    namespace rig. Met in wave 1 for the acceptance journey (PoC-A to D).
    No lab exists yet (TASK-0011 waits on the owner's hardware input);
    wave 3 builds detection, a witness and a stand-in fence on the rig
    instead (see [Direction after wave 2](#direction-after-wave-2)).
11. **Verdict-changing work merges with `--no-ff`** (proposed during
    TASK-0006, approved by the owner 2026-12-13). This is the recommended
    flow: a change that alters expected verdicts is done on a local
    branch, the `acceptance/`-only commit first, then the code commit,
    then `git merge --no-ff` onto the main branch. It is the one exception
    to "`just e2e` before every commit": branch commits may fail tests;
    the full gate must pass on every first-parent commit of the main
    branch. The acceptance-commit rule judges every commit a merge brings
    in, and the merge itself by its own changes (`git diff-tree --cc`), so
    an "evil merge" editing `acceptance/` with other paths is flagged.
    **Lint does not block commits** (owner, wave 2: "lint does not matter,
    this is rapid R&D, prototypes and eval"). `just lint`, the
    acceptance-commit rule included, reports what to fix; it is not a
    gate. The flow stays recommended because it keeps a fix from quietly
    weakening the test that caught the bug. Details: `acceptance/README.md`.
12. **Resident standby with a receiver outside QEMU** (PoC-A2, hyp
    H-1824b70d, H-848ef626). Both QEMUs keep guest RAM in a shared
    `memory-backend-file` with `x-ignore-shared`. The standby QEMU is started
    before any failure and never runs a vCPU; our receiver writes committed
    pages into its RAM file. At promotion: redo, one device-state load, `cont`,
    `announce-self`; about 11 ms.
13. **Cut in the fork, receive with stock QEMU** (PoC-C). One QMP command,
    `x-bennu-cut`, on the stopped VM: device state to memory (no RAM
    sections), final dirty sync, copy of the dirty pages of the shared RAM
    block, written as one batch. A 294-line patch; it borrows migration's
    dirty sync and COLO's cut order, not COLO's code. The standby loads the
    device stream with stock `migrate-incoming`. Not reused: COLO's receiver
    (decision 12 instead) and `filter-buffer` (rejected table).
    Since TASK-0080 the pages go out in one vectored write from guest RAM,
    `resume` fuses stop, cut and cont into the one command (used where
    nothing needs the guest held after the cut, i.e. without the
    cross-check), and the vmdesc is left out unless a device compare
    needs it. The batch checksum is CRC-32C (SSE4.2), computed once per
    side, and the device state ships as an XOR delta against the parent's
    with a CRC of the whole state.
    This shipping path (fused cut, no vmdesc, delta, output-bg, detector
    promotion through the witness's grant, TASK-0109) is locked in by `poc-c-production` (TASK-0083), which
    also fails one fused cut after the bitmap was cleared and retries it
    unfused in the same stopped window. A standby loading a stream
    without vmdesc logs QEMU's "Expected vmdescription section, but got
    0" and goes on; the journey requires that line as its proof, so it
    stays unsilenced.

14. **The output gate is QEMU's epoch-tagged queue** for every fork-cut
    run (PoC-E, TASK-0050; closes former open decision 1). PoC-A/A2 cut
    with stock `migrate` and still gate with `sch_plug`. `filter-bennu` on the guest's netdev
    holds every guest packet tagged with the filling epoch; `x-bennu-cut`
    closes the epoch, `x-bennu-release` releases epochs up to E in order,
    nothing is dropped; the first packet held in an epoch emits
    `X_BENNU_OUTPUT_HELD`, the output policy's trigger (no backlog poll),
    and the stall watchdog asks `x-bennu-queue`. No vmstate, so the
    device stream is unchanged. `sch_plug` stays on the uplink only to
    observe. The gate oracle judges the switch capture against the
    standby's own ack stamps (`acks`), never against QEMU's releases; the
    emitter capture is `filter-dump` ahead of the queue. Planted
    passthrough and release-ahead queues both give `early-frame`; the
    crash points activate whole generations behind it. Cost measured on a
    heavily loaded host: `x-bennu-release` over QMP is 1-2.5 ms slower
    than a netlink plug release, so transaction hold is a few ms longer,
    not shorter (hyp H-bc63db94, falsified at confidence 0.7). Chosen for
    design (one choke point, many epochs, no host qdisc, a path to
    a bound in one place), not speed; the cost is to be remeasured on a
    quiet host. Bounded by tail drop (TASK-0061).

15. **The witness is a second detector; the primary serves on unprotected
    by default when its partner is lost** (owner, 2026-12-15, after the
    weather matrix and an MPED review). The primary's heartbeat also
    reaches the witness; a standby asks the witness before it stops acks
    and claims, and the witness grants a non-holder only when it has
    itself not heard the holder (two observers on two paths), fencing
    first as before. When the primary's oldest unacked epoch exceeds
    `--unprotected-after` (default 1000 ms; `never` keeps holding), it
    asks the witness for the next term; on the grant it releases without
    waiting for acks and the standby, now behind released output, is
    refused and must resync. Invariant 1 becomes: no standby whose
    generation predates released output is ever promoted. Loud by
    design: a log line, a status field and the term change. The witness
    pushes no decisions and keeps no link statistics; it must sit in a
    third failure domain (deployment requirement, untestable on the rig).
    Planned switchover is an operator tool, not MVP. MVP storage is
    RAM-only; a read-only boot disk is later work. Tasks: TASK-0150,
    TASK-0136, TASK-0151, TASK-0144.
    **Built: the second detector (TASK-0150).** The supervisor sends the
    same heartbeats to the witness from a second thread and socket; the
    witness keeps per node when it last knew it alive (arrival minus the
    QEMU stall the heartbeat reports) and grants a claim only after 50 ms
    of its own silence (`witness::decide`). The standby claims while it
    still applies; a refusal carries the age and leaves it applying, and
    it asks again when the witness's timeout can have passed. The ICMP
    probe stays in front of the witness: dropped, a sender stall at load
    ~85 with the primary's witness link cut failed a live primary over
    (1 of 3 runs), since a witness that cannot hear the primary refuses
    nothing; kept, it refuses the stalls and the witness refuses the
    bursts that eat the probe too. The probe goes out 10 ms before the
    timeout expires, so its answer is known at the expiry (TASK-0159:
    last heartbeat -> detected 57-60 ms against 66-72). A partition that lets the
    witness hear the primary (a replication cut, a 2 s outage) is ridden
    out: the primary holds its output until the link returns (TASK-0136
    decides what a long one ends in). Both senders live in one process,
    so a hung supervisor silences both: a failover at the silent bound,
    as before (TASK-0110). Measured in `eval/comparison.md`.
    A QEMU that dies under a live supervisor is said, not waited out
    (TASK-0133): once a monitor closes, both heartbeats, and a last
    datagram before the supervisor exits, carry `qemu-stall-us` at its
    maximum (`detect::QEMU_GONE`). The standby claims at once (cause
    `qemu-gone`); the witness takes the node as long silent, ignores
    older beats of that sender, and fences before it grants, so a false
    notice costs a failover, never a second emitter
    (`partition-false-qemu-gone`). Fault to next reply is still about
    220 ms (220-223 in 3 runs at load 7-17, RARP at 22-31 ms): the
    client's request sent after the kill reaches the dead tap, and
    without the journal (not in the node path, TASK-0097) the reply waits
    for the client's retransmit (about 214 ms after its first send).
    `pocj-qemu-dies` (journal on) replies 22-36 ms after the fault, the
    control `partition-qemu-dies-rto5` 30-55 ms (load 10-24; hyp
    H-255253da). `partition-client-cut` replies sooner because its
    request reached the guest before the unplug (one run's captures
    checked).
    **Built: run-unprotected (TASK-0136), on by default.** The trigger is
    the age of the batch in flight (`unacked-ms`), not the oldest held
    frame: it is what the supervisor waits on (a bounded send and ack
    read, no query on the hot path), it leads the frame age by up to a
    batch (TASK-0148: they agree within 0.1-1.2 s in stalls), and it
    also sees a standby that stopped acking a silent guest. Past the
    bound the supervisor claims the next term carrying its own; the
    witness grants the holder at once and fences nobody (`Decision::Sole`:
    a standby the witness can still hear is left to resync, and one it
    cannot hear can never be granted anyway; there is no unfence). On the
    grant the supervisor logs `unprotected term T`, switches the queue off
    (`filter-bennu` releases everything held and passes; gate log `open`),
    closes the replication stream, writes `status` (`role primary`, `term`,
    `protected no`) and keeps heartbeating. The standby's next claim
    carries the old term and is refused stale-term: it ends non-zero, to
    be seeded again (a restarted witness restores the sole lease). Since
    TASK-0093 it exits 3 (`resync-needed`), and a standby whose stream
    ended while heartbeats still pass asks the witness's lease (`lease`)
    every 250 ms and ends the same way once another node holds a later
    term, instead of waiting for the primary to die.
    A replication stream error (closed, reset, a failed write, also in a
    live seed, whose writes are bounded by the same bound) means the
    standby is lost, however it ended (TASK-0157): the supervisor logs
    `standby-lost` and asks at once, not after the bound; a receiver
    killed with its links up -> next reply 12-13 ms. With `never` a
    stream error still ends the supervisor, holding.
    Errors by class (TASK-0169): standby lost -> unprotected through the
    witness (above); primary lost (its QEMU closed the monitor) -> the
    supervisor ends; a failed self-check (the stall watchdog) -> it
    degrades the same way, logs `self-check-failed` and its status says
    `degraded <why>`, instead of ending with the gate held (on a node
    that ended in a failover; `fence-self-check`, red control
    `fence-self-check-never`). The supervisor owns the phase (seeding,
    protected, unprotected); the heartbeat and the status file carry it.
    Role outcomes travel as a value (`end.rs`), mapped to exit codes once
    in `main.rs` (TASK-0167).
    An ack is no proof of the lease (TASK-0158, H-f99f0c4f): one that
    waited past the witness's 50 ms holder timeout may have crossed a
    failover whose fence was lifted since, so before releasing on it the
    supervisor reads the lease: its node and term, release; anything else
    ends it lost-lease (exit 4), holding; no answer, hold and ask again.
    Limits: both apply to cut capture with one batch in flight only
    (`--inflight` above 1 and the PoC-A2 delta path neither go sole nor
    read the lease); a faster release rests on the fence alone; while
    the witness is unreachable a slow ack holds output until it answers,
    even with a healthy standby.
    Witness unreachable: the primary keeps holding and asks again every
    bound. A stale-term refusal of the primary's own claim (the standby
    won the term) ends the supervisor, holding. A replication stream
    carries the term in a hello (TASK-0143), so a newer sender is never
    continued onto a stale standby. Limits: cut capture with one batch in
    flight only (PoC-G pipelining never goes sole); unprotected stays
    unprotected until a standby answers: every `--reprotect-ms` (150 ms; 1 s before TASK-0161) it
    tries the standby's address, and a receiver that took the current term
    from the witness's lease (`--term lease`) is re-seeded (TASK-0138:
    kill -> re-protected 2.1-2.2 s at 128 MiB, three cycles in a row, then
    a failover onto the re-seeded standby, checker PASS); 2 s outage: fault
    -> next reply 1.04-1.09 s against 2.70-2.73 s held.
    A replication-only partition with both nodes up (`partition-repl-cut`,
    10 runs, `just repl-partition`) gave one holder every time, the
    primary under term 2, never two emitters. A primary that opens its
    gate without the grant can emit beside the promoted standby only
    where the witness granted that standby, which it never does while it
    hears the primary: the plant bites on the fenced old primary
    returning (`partition-old-primary-returns-open-without-grant`, FAIL
    two-emitters, 3 of 3).

## Open decisions

1. *(Closed by decision 14.)*
2. **Fencing mechanism.** Wave 3 fences on the rig with a switch-port cut
   ordered by the witness (TASK-0066), a stand-in that tests the protocol.
   The real mechanism needs the lab (TASK-0011, TASK-0012; no lab yet).
   Candidates: switch-port / SDN cut, BMC power-off, lease-based
   self-fencing. For network output the standby's per-epoch ack already
   acts as a lease: a primary cut off from the standby releases nothing
   more. So the fence earns its place against delayed or in-flight acks
   (and later disk writes), not against a plain replication cut.
   **Built on the rig (TASK-0066):** a witness process holds one lease
   `(term, holder)` and grants `T+1` only to a claim carrying `T`, after
   its fence agent (in the switch namespace) cut the holder's ports and
   the rig logged the fence; a fence not confirmed within 2 s is a
   refusal (fail closed). The lease is synced to its state file before
   the grant is answered, so a restarted witness refuses a second `T+1`
   (shown by `fence-partition`, which kill -9s the witness with its state
   on the run directory's ZFS). Since TASK-0094 a grant writes one slot
   of a two-slot file in place and syncs the data (term T in slot T mod
   2: a torn write leaves the lease before it), where it staged, synced,
   renamed and synced the directory: one sync instead of two. The standby's detector stops acking for good (a flag set under
   the apply lock; until TASK-0109 only the lock's guard, which the
   detector dropped on return, so the old primary's next batch could be
   acked after a self-promotion: hyp H-174fae63), then claims, and
   promotes only on the grant, on every detection path (TASK-0109: no
   promotion on detection alone; in a kill run the fence of the dead
   primary is logged as a note, the kill staying the authority
   change); without one it retries and never promotes (an outage).
   While protected, the primary releases epoch E only on the standby's
   ack of E; one that lost its standby holds its output until it is
   granted sole holder of the next term (decision 15, TASK-0136), and
   then serves on unprotected. The delayed-ack plant shows what the fence is for: an ack
   already queued toward the primary when the partition starts reaches it
   after the standby promoted, and the primary releases the reply; with
   the fence it is dropped at the cut port, without it the switch sees
   two emitters (`fence-delayed-ack`, `-no-fence`).
   **The ack-then-apply window (decision 2, TASK-0080):** the primary may
   release E while the standby still applies E. The fence is not what
   covers it: the detector takes the apply lock, so it waits for an
   apply in progress, and promotion redoes the newest committed batch;
   every frame the primary released belongs to an epoch the promoted
   generation holds. A frame in flight from the primary's tap at the
   fence either passed its switch port before the cut took effect, and
   so before the `fence` line, the grant and any frame of the standby
   (one handover, not two emitters), or meets the cut and is dropped.
   The rig's cut is a `tc` drop whose return means the filter is in
   place; a real switch or BMC fence must confirm only once the port
   forwards nothing more, its queues included, or the witness must wait
   out a drain bound before granting (a lab requirement, TASK-0012).
3. **Detection heartbeat period and timeout** (TASK-0065). Whether a
   timeout below the client's 200 ms RTO floor holds without false
   promotion is to be measured, not assumed. First local numbers
   (hyp H-34384181): a UDP heartbeat every 10 ms on its own socket and
   a 50 ms timeout on the receiver, which then promotes through the
   rig's promotion path and acks nothing more. No false promotion in
   the runs so far; last heartbeat to detection 50-51 ms; kill to
   promoted (standby's RARP) 110-226 ms on a heavily loaded host, under
   the asserted 250 ms bound. The heartbeat came from the supervisor,
   not the guest, so a hung QEMU with a live supervisor was never
   detected (closed by TASK-0072, below).
   **Under host load (TASK-0109, eval/comparison.md):** at load ~100 the
   50 ms detector false-promoted in 3 of 48 runs before and 2 of 66
   after giving heartbeats their own band on shaped links and expiring
   only on an empty socket (not significant). The large gaps logged
   are sender stalls: the supervisor's heartbeat thread waits for a
   CPU (34-39 ms seen; a stall past 50 ms would be a detection; the
   false detections themselves were not caught with that log on). Kept at 10 ms / 50 ms: N
   misses is the same timeout, and a jitter-tied timeout does not see an
   isolated stall coming. Since the grant is on every path a false
   detection is a spurious failover (the live primary is fenced), not
   a second server; the sender's scheduling is a lab question
   (TASK-0110). TASK-0114 caught them: of 7 false detections in 270
   runs, 4 followed a 56-59 ms sender gap that was run-queue wait, 2 a
   sender that was blocked or asleep (0 wait), not waiting for a CPU,
   and 1 went unlogged. Pinning the two sides to separate sockets, or the sender alone
   to one CPU, did not help on this shared host (no CPU can be isolated
   without privileges), so it stays opt-in (`BENNU_PIN_*`).
   **Confirm step (TASK-0113; the witness follows it since TASK-0150):**
   on a timeout the detector first sends
   one ICMP echo to the primary's replication address (10 ms deadline);
   an answer refuses the claim and re-arms the timeout (until TASK-0072
   at most 3 times in a row; now within the silent bound, below).
   On the rig echoes stayed under 2.2 ms while heartbeat gaps reached
   89 ms; false detections at load ~100 went from 3 of 120 to 0 of 120
   (not significant alone; 4 claims refused at 50 ms, 4 more in a 25 ms
   trial that did not shorten kill -> reply), for +11 ms on every true
   detection. The rig has one kernel for both nodes, so the probe is
   unproven against a real loaded primary host (lab).
   **Progress (TASK-0072):** each heartbeat carries how long QEMU has
   left a `query-status` on a monitor of its own unanswered without
   making progress: time counts only while QEMU's main thread neither
   ran nor waited for a CPU (and its vCPU and the asking thread did not
   wait for one), so SIGSTOP or a deadlocked main loop counts and a busy
   or CPU-starved QEMU does not; an idle guest still answers QMP. 200 ms
   of that while the standby holds a generation is a hung QEMU, detected
   without the probe. Unanswered time alone failed over a live, starved
   primary at load ~100 with 150 ms and again with 300 ms (1 in 30 runs
   each). The probe's cap became a time bound: an answered probe refuses
   only within 200 ms of the last heartbeat, since a hung supervisor and
   a starved heartbeat thread look the same from the standby.
   Measured (eval/comparison.md): QEMU frozen, detected 202-225 ms after
   the freeze; supervisor frozen, 200-219 ms (load ~100); no false
   detection in 30 stress runs at load ~105.
   **Under network weather (TASK-0128, eval/comparison.md):** loss up to
   5 %, jitter, reordering, rate caps and outages under 50 ms are ridden
   out; every replication outage of 50 ms or more fails over (the probe
   crosses the dead link), safely. Burst loss on the replication link
   (gemodel, bursts of about 3 packets) failed over a live primary in 6
   of 8 runs, since one burst eats the heartbeats and the probe alike, and
   stalled the replication stream for 10 s or more in the other 2 with
   heartbeats alive and nobody taking over. The stall was the replication
   socket's retransmission timer: 200 ms floor, doubling to 12.9 s over
   six lost retransmissions of one segment (TASK-0148). Both ends now set
   `TCP_RTO_MIN_US` 50 ms (above the peer's delayed ack; 10 ms gave
   spurious retransmissions on a clear link), `TCP_RTO_MAX_MS` 1000 (the
   kernel's smallest) and thin-stream linear timeouts (`tcpopt.rs`); no
   user timeout, so a stall never ends the connection or changes a role.
   Flapping's hold p99 fell from 0.47-1.29 s to 170 ms. With heartbeats
   clear (`weather-burst-data`) 6 of 8 runs ride out (5 of 8 before);
   the rest stalled 11-15 s, one lost retransmission per second, which
   netem's per-packet burst model allows at any floor. Bursts bounded in
   time (TASK-0153: whole-link outages of 1-40 ms, about one per 200 ms,
   each step one netlink call stamped to 0.5 ms) stall nothing past
   372 ms in 8 runs: the long stalls are the model. The needless
   failovers are not: 5 of 8 runs failed over, each on two bursts 1-5 ms
   apart (a 50-70 ms silence); no single burst of up to 40 ms did. What
   a stall should end in is TASK-0136 (unprotected with the witness's
   grant), and the needless failovers of one burst eating heartbeats and
   probe are TASK-0150.
4. **Primary cut from its clients** (TASK-0132, decided 2026-12-16: in
   scope for the MVP, cheapest form). With the primary's client uplink
   dead and its replication and witness links up, heartbeats, acks and
   the probe all flow, so nobody detected it: an outage. Now the
   supervisor watches its uplink's carrier (`uplink <if>` in the node
   config, `uplink.rs`) and, once it has been down for 50 ms
   (`UPLINK_DOWN`), steps down and says so in its heartbeats to the
   standby and the witness (`UPLINK_GONE`, TASK-0183), read as the
   `qemu-gone` notice is: the standby claims at once, the witness takes
   the primary as not heard, fences and grants. A notice is withdrawn
   only by a later beat; a forged or stale one costs a needless failover,
   never two emitters, since the witness fences before it grants. A
   standby's claim carries its own uplink's carrier (`claim <T> <node>
   uplink up|down`); the witness grants another node's term only with it
   up, so a standby cut from the clients too is refused and the primary
   keeps the lease (its standby keeps acking while refused). On the rig
   (`partition-client-cut`, the uplink unplugged: node-side end down plus
   the port cut) fault to next reply took 268-275 ms in 3 runs at load
   16-35 with the silence, 74-79 ms with the notice (load 22-29); the
   planted `-standby-down` (primary steps down with its uplink up, the
   standby's unplugged) is refused every claim and served by the primary, and
   fails (reply-timeout) with the witness's check removed. Not covered:
   a live link to a dead switch or gateway beyond it (no gateway ping,
   by decision), and a flapping carrier just under the bound.

## Direction after wave 2

**Wave 2 established**, on the local rig with the fork cut and the resident
standby:
- A promoted guest is whole: the non-shared RAM blocks (BIOS, `pc.rom`,
  ACPI blobs) ship once in the seed, and a promoted guest reboots
  (TASK-0045).
- A failed cut keeps its dirty bits and is retried once in the same
  stopped window; a stock `migrate` is refused while tracking (TASK-0046).
- The standby's device state after load equals the primary's at the
  promoted cut, modulo single-field ignore entries with fixtures; a QEMU
  kvmclock bug when saving a loaded, never-run VM is fixed in the fork
  (TASK-0047).
- Each named crash point (mid-cut, mid-transfer, after-commit, after-ack,
  mid-apply) activates the whole expected generation (`just crash-sweep`,
  TASK-0048).
- output-bg is the default cut policy (decision 8; TASK-0049, TASK-0054);
  the output gate is QEMU's epoch-tagged queue for every fork-cut run
  (decision 14, TASK-0050); `checkpatch.pl` runs in `just lint`
  (TASK-0053).

**Remaining gaps:**
- No failure detection: the rig promotes right after the kill, so
  kill-to-reply (about 0.25 s) excludes detection, and no project code
  decides who serves.
- No witness, fencing or partition run: milestone 4 is untested. (Done
  on the rig in wave 3, TASK-0066: see open decision 2.)
- The queue is unbounded (TASK-0061); its release costs a QMP round trip
  (hyp H-bc63db94, measured on a loaded host only). PoC-A/A2 still gate
  with `sch_plug`.
- Checks with known holes: device state compared at promotion only
  (TASK-0059); CMOS ignored whole (TASK-0058); mutable blocks assumed
  read-only after the seed (TASK-0056); no kill in the cut-retry window or
  on the standby (TASK-0060); one fixed background interval (TASK-0064).
- The fork commits await the owner's review and Signed-off-by.
- No lab yet: TASK-0011 waits on the owner's hardware input, so fencing
  latency, real takeover and power loss stay unmeasured (TASK-0012).

**Wave 3**, in order: a checker that can judge partition and fence runs
(TASK-0069: a fence event as the authority change, emitters judged on
delivered frames, two-emitters and promoted-before-kill rules); local
failure detection and autonomous promotion (TASK-0065); a witness and
local fencing (TASK-0066); the queue bound (TASK-0061); the partition
matrix on the composed system (TASK-0067, which also covers standby-side
kills); re-plan (TASK-0068). The lab (TASK-0011, TASK-0012) starts when
hardware exists.

Why local detection belongs in wave 3: kill-to-reply excludes detection
today, though the metric counts it and it dominates takeover; and
promotion is decided by the rig, so "at most one node serves" has never
been exercised by project code. A heartbeat on the replication link needs
no hardware, and the witness, fence and partition cases build on it. A
switch-port cut in the switch namespace stands in for the fence, so the
lab later measures the fence's latency, not the protocol.

**Pipeline speed cycle (TASK-0080)**, measured with `measure-output-{txn,writer}`,
three runs each (ranges over runs of the p50s; the after runs on a busier host,
load 15-17 against 4-6): txn pause 9.5-14.3 -> 4.3-9.5 ms, txn hold
17.8-26.0 -> 6.6-14.6 ms, txn ship+ack 2.7-4.1 -> 0.7-1.4 ms, txn batch 412 ->
286 KB (device state 79 KB raw, about 270 bytes as a delta); writer hold
95-132 -> 35-37 ms, writer ship+ack of a 4.5 MB batch 33-47 -> 9-12 ms.
Both registered targets were missed: ship+ack under 10 ms held in some runs
only (TASK-0085: the standby's commit), txn pause p50 at most 5 ms in one
run of six. The pause floor is now QEMU's own: the device save (virtio-net's
1024-queue arrays, about 1.1 ms quiet) and the vCPU register sync (TASK-0082).

**Packet journal (PoC-J, TASK-0081, hyp H-c24468ec).** The client's
frames are mirrored to the standby (on the rig `tc mirred` of the
client's switch port into a journal link) and kept in a ring; each batch
carries the guest frames the gate held for its epoch (`x-bennu-cut`
`frames`). Only after the witness's grant and the promotion does the
standby re-emit the promoted epoch's frames and inject the client frames
journaled since the ack of that epoch's parent (the cut of E follows the
primary's read of that ack); duplicates are dropped by TCP. Measured with
the primary isolated (every link cut on ack 150), the fence path,
3 seeds each on txn and kv: fault -> next reply 77-91 ms (p50 about
83 ms) against 217-224 ms for the same fence path without the journal
and for the shipping path's kill; the target (p50 under 150 ms, stock
client) is met. With the client's `rto_min` at 5 ms, PoC-J measures the
same (68-84 ms), so the client's timer no longer decides it; what is
left is detection (about 47 ms of the 50 ms timeout), fence and grant
(about 5 ms) and promotion (about 20 ms, of which the shipping path no
longer pays the 7-13 ms test-only resave since TASK-0096; the re-emit is
parsed before `cont`, and fault -> re-emitted fell from 91-120 to 70-90 ms;
the probe of TASK-0113 adds 10 ms; since TASK-0112 redo, ROM blocks and
the device-state load run while the claim is out, once acks stopped, and
only `cont` waits for the grant: grant -> `cont` fell by about the
claim's 5-8 ms, inside the end-to-end noise). A standby that re-emits
before the fence is caught as
`two-emitters` (`pocj-early-reemit`). Local rig only, loaded host; the
lab's mirror and its failure modes are TASK-0097.

**Page encoding (PoC-H, TASK-0077, hyp H-c0802c07).** The supervisor
setting `--pages raw|zlz4|xlz4` (raw is today's batch, byte for byte)
encodes the dirty pages after `cont`: zlz4 marks zero pages and
lz4-compresses the others; xlz4 first XORs each page against the version
the standby holds, which the primary keeps as a full shadow of guest RAM
(128 MiB). The standby decodes against its RAM file before the commit, so
committed records stay raw and redo stays an idempotent copy. 3 seeds per
cell (`eval/comparison.md`): xlz4 ships 25-30x fewer bytes per cut than
raw on txn and kv and 80x fewer on the RAM writer, for an encode of
0.4-1.8 ms per cut on txn and kv (5 ms on the writer) and a standby decode
of 0.4-0.8 ms (8-15 ms on the writer) before its ack. On the rig's veth
link this buys no hold: kv hold overlaps raw's, the writer's is worse.
Recommendation: keep raw as the default on the rig; take xlz4 (not zlz4,
which it dominates on bytes at the same CPU) to the first bandwidth-limited
link, where bytes are hold. A delta against a wrong base decodes silently
and stays wrong under later deltas; the full-state oracle names it
(`poch-xor-base`), a CRC over the decoded pages would refuse it
(TASK-0098).

**Shaped link and K in flight (TASK-0101, PoC-G TASK-0076; hyp
H-8f49b5f6, H-4ec8580d).** Eval names take a shaped replication link
(`-1g`, `-1g5`, `-1g20`: netem 1 Gbit each way, RTT 0, 5, 20 ms) and
`-k<N>`. On the PoC-J path, 3 seeds per cell (`eval/comparison.md`,
shaped-link section): with xlz4 pages the kv hold p50 on 1 Gbit + 5 ms is
14.6 ms against 17.8-19.0 raw, txn/s 38.5 against 31-35; the RAM writer
on 1 Gbit holds 30 against 52 ms. At RTT 20 ms the round trip dominates
and kv holds overlap. Recommendation: xlz4 pages on any link that costs
bandwidth (1 Gbit and below), for its CPU (+0.5-1 ms per cut), the
standby's decode before the ack, and a full RAM shadow (TASK-0099 bounds
it); raw stays the veth default. PoC-G: the supervisor setting
`--inflight K` ships without waiting for the ack, releases on each ack
in order, and takes no cut while K are in flight (the filling epoch and
its dirty bitmap are the squash queue); the gate log declares `inflight
K`. With the eval's one synchronous client no cut ever overlapped, so
K=2 bought nothing (hold equal or 1-2 ms worse) and stays off; the
journeys `pocg-inflight` (PASS, two in flight at the kill) and
`pocg-release-next` (planted release of E+1 on the ack of E: FAIL
missing-id) show the mechanism and its check; with K>1 parked they run
in `just pocg`, outside the e2e budget. Judge K>1 again only with
a workload whose output arrives while a batch is in flight.

**Pre-ship rounds (PoC-F, TASK-0075, hyp H-fd21007f).** The dials are
retention tau (when within an epoch a page ships) and the background
interval B (how long a silent epoch lasts); every page dirty at a cut
still ships with it, so effective retention is min(tau, time to the next
cut). Built on the dirty bitmap (TASK-0115 corrected the earlier reason
"no PML on this host": KVM's dirty ring runs on write-protect faults
without PML, this host accepts it, and the fork's cut works in ring
mode; ring and bitmap paused alike at 128 MiB):
the fork's `x-bennu-preship` syncs and clears the bitmap while
the guest runs and counts K clean rounds per page; the supervisor
(`--preship R,K`, rounds anchored on the last cut) sends due pages as
`preship <E>`; the standby stages them in memory and folds them into
batch E's redo record at its commit, never into the RAM file before
(`crash-mid-preship` activates E-1 whole; the planted early apply is
`torn`). Raw pages only. 1 Gbit, 3 seeds (`eval/comparison.md`): with a
steady client nothing comes due before the cut (0-1.2% pre-shipped, the
same bytes and hold; tau at or above the cut interval ships nothing);
after a 16 s silence of the walking writer the first reply holds
86-164 ms at B=10 s with tau 50-200 ms against 367-393 without, and
42-66 against 70-78 at B=1 s; kv 41-95 against 104-147 (B=10); no gain
for the RAM writer, whose hot set never comes due, at 2-4.5% guest
slowdown. The model's cliff below the hot set's rewrite interval is not
reachable with K=2 and 2-5 ms rounds. Recommendation: a setting, off by
default, B stays 1 s; next the standby's commit of a large staged set
(70-100 ms, TASK-0106) and xlz4 composition (TASK-0107).

## MVP checklist

The MVP is what a first real deployment needs: two KVM hosts and a witness
in a third failure domain protecting one RAM-only guest (1-4 vCPUs, up to
8 GiB, one virtio-net NIC), started from one config file per host
(decision 15, TASK-0144). Status as of v0.1 (2026-12-16), single-host rig
unless noted; the task named carries the remaining work.

| Item | Status |
|---|---|
| Output commit, consistent cut, whole-generation activation (milestones 1, 2) | done |
| Failover keeps client connections, sub-second (milestone 3 behaviour) | done on the rig (77-91 ms); two hosts: TASK-0140 |
| Partition-safe promotion: witness, fence, one emitter (milestone 4) | done on the rig; real fence: TASK-0011, TASK-0012 |
| Primary serves on unprotected when the standby is lost (decision 15) | done on the rig (TASK-0136; `just repl-partition`: 10 replication-only partitions, one holder each) |
| Re-protection after standby loss and after failover | done (about 2.2 s at 128 MiB) |
| Seeding at size over a real link | partial: live seed passes until small or not shrinking, first-cut pause 4-22 ms over 100 Mbit and 1 Gbit at 8 GiB, within 3x steady or named (TASK-0155); seed pass 1 holds QEMU's main loop only for its dirty-log read and 256 MiB clear chunks, the bitmap walk on a worker (TASK-0152, TASK-0180: longest guest frame wait across an 8 GiB live seed 1.7-3.3 ms at load 3-4, 7-14 ms at load 60-80; was 55-126, then 27-33) |
| Guest reboot under protection | done (TASK-0056) |
| Node agent from one config file | done (TASK-0137); restarted by systemd: a killed receiver or supervisor ends the node, which comes back a standby and is re-protected (`reprotect-receiver-killed`, `failover-cycles-supervisor`, TASK-0139), also when restarted at once while the lease still names it: a node boots a fresh guest only once (`failover-restart-now`, TASK-0176) |
| Immediate takeover when QEMU dies | done on the rig (TASK-0133: the supervisor says QEMU is gone; kill -> promoted 39-82 ms at load ~57, was 388-916 ms waiting out the silent bound) |
| Witness lease survives power loss | done (TASK-0094): synced before the grant, one in-place slot write; fence -> granted 1.3-1.6 ms on the dev host's ZFS at load ~9 (was 2.6-3.3; under load ~110 the bare write is 19-29 ms against 41-145); the lab witness's disk: TASK-0012 |
| Release build without fault plants | done: `bennu` and QEMU of `.#bennu` carry no plant (`just release-check`, TASK-0162) |
| Packaging, systemd units, shipping binary name | done: `.#bennu` (`bennu`, QEMU, `bennu-node` and `bennu-witness` units), `nix copy`-able; units run under systemd in a NixOS VM (`just units-test`); heartbeat senders and the standby's detector run SCHED_FIFO 10 (TASK-0177; measured only as a proxy in a VM, the lab: TASK-0110); no fence-agent unit until a real fence (TASK-0011) |
| Operator status command | done: `bennu status` (role, term, phase, newest acked epoch and its age; exit 1 unless a standby or a protected primary); journeys check it reads protected -> unprotected within 2 s of a lost standby and seeding -> protected on a rejoin (TASK-0142) |
| Link security | done on the rig: replication, heartbeats, probe and witness traffic through a WireGuard mesh of both data nodes and the witness (`-wg` eval cells: hold, failover and detection unchanged within 3 runs, seed ranges overlap; eval/comparison.md); each node drops packets for a tunnel address that did not come out of `wg0` (one nft rule), so a forged heartbeat, claim or batch ack from a clear segment goes unheard (`forge-heartbeat`, `forge-claim`, `forge-ack`, each also shown accepted without the rule); node configs on tunnel addresses fail over (`node-tunnel`). Static keys only; the shipping package sets up neither tunnel nor rule (host configuration, README); the fence agent's link stays clear until a real fence (TASK-0011) |
| Two physical hosts, power pulled; p99 failover (milestones 3, 5) | missing, blocked on lab hardware: TASK-0011, TASK-0012, TASK-0140 |

Out of MVP: more than one standby, writable disks, planned switchover
(TASK-0151), SMP pause tuning (TASK-0126), pre-ship, archives and other
opt-in PoC paths.

## Milestones

0. **Spikes and PoC (local only).** Which COLO/migration mechanisms the design
   can borrow; cost of full checkpoints; dirty-logging coverage; then a rough
   RAM-only PoC of checkpoint failover between two local QEMUs, and bandwidth
   per cut policy. Fencing latency on real hardware follows only after this.
   Done in wave 1, except fencing.
1. **Local capture and restore.** Seal checkpoints repeatedly; restore any
   retained one in a second QEMU; guest counter, checksum, timer continue from the
   same boundary. With stage 2: hold a follower at `C₀`, apply `D₀₂`, compare with
   an independent `C₂`.
2. **Transactional paused receiver.** Full seed then framed incremental batches
   over TCP. Kill the sender at every record boundary and mid-apply; standby
   always activates a whole generation.
3. **Two-host failover demo.** Reference workload; pull primary power; connection
   resumes; no acknowledged transaction lost.
4. **Partition-safe promotion.** Witness and enforced fencing; replication-only
   partition with both hosts client-reachable; at most one host serves.
5. **Repeatable sub-second failover** at p99 under the declared workload.
6. **Later:** archive followers with independent cursors and composed deltas,
   former-primary rejoin, additional devices, stage 3 if measurements demand it.

## References

- Cully et al., *Remus: High Availability via Asynchronous Virtual Machine
  Replication*, NSDI 2008.
- O'Callahan et al., *Engineering Record and Replay for Deployability* (rr),
  arXiv:1705.05937.
- QEMU: COLO, background snapshot, record/replay, `filter-buffer`, `replication`
  block driver, KVM dirty logging / dirty ring documentation.
