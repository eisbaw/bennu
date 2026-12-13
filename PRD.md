# PRD: Remus-style continuous checkpoint failover for QEMU

Status: draft. See [Decisions](#decisions) and [Open decisions](#open-decisions).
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
- Pipelining (more than one checkpoint in flight).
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

1. **Output commit.** No packet leaves the primary, and no disk write is
   acknowledged to the guest in a way a client can observe, before a standby has
   committed a checkpoint covering the state that produced it.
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
- **Standby**: same machine and CPU model, instantiated and kept paused. vCPUs
  stopped, NIC disconnected, timers and I/O callbacks inert. Holds the last
  committed generation in memory, so promotion needs no boot and no fetch.
- **Witness / supervisor**: external. Replica selection, promotion decisions,
  fencing. Capture and device handling stay inside QEMU on the primary.

### Staged implementation

Each stage moves on only when its measurements say so.

| Stage | Capture | Exit criterion to next stage |
|---|---|---|
| 1. Full checkpoint | Pause, capture whole machine against a matching private disk generation, resume. No dirty tracking. | End-to-end failover test passes. Bandwidth or pause time too high for target workload. |
| 2. Cumulative dirty bitmap | Track dirty RAM pages and fixed-size disk blocks since last ACK. At the cut: park vCPUs, drain I/O, copy marked values + CPU/device state into one immutable batch, swap to a clean bitmap, resume. | Pause time per dirty MiB too high for target reply latency. |
| 3. Concurrent capture | Copy dirty pages while the guest runs (first-write preservation). Only if stage 2 measurements demand it. | — |

### Stage 2 protocol (one protected standby)

| Event | Primary |
|---|---|
| Guest runs | Set a bit per modified RAM page or disk block. Repeated writes cost nothing extra. |
| Sender ready | Park vCPUs, drain device I/O, sync dirty tracking, freeze bitmap. Copy marked values + CPU/device state into batch `E`. Close packet FIFO `E`. Switch to clean bitmap. Resume. |
| Batch `E` in flight | Send asynchronously. New writes accumulate in the active bitmap. No new cut while the sender is busy. |
| Standby ACKs `E` | Release packets through `E` in order. Retire the batch. |
| Transfer interrupted | Keep the batch and retry. On reconnect the standby reports its committed ID. |

Standby: stage batch against its named parent, verify parent/lengths/integrity,
publish atomically, then ACK.

Promotion: discard incomplete staging, acquire exclusive authority (fence),
activate the committed disk and devices, connect the NIC, start vCPUs.

Disk: private disk only, fixed-size blocks. A small overwrite may send a whole
block; accepted for v1 in exchange for no extent-splitting logic.

Network: egress queue in QEMU before TAP, ordered, tagged by epoch, bounded.
When replication stalls, apply backpressure rather than grow without bound.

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
| Promotion on heartbeat loss without fencing | Partition only the replication link, keep both client paths up; test observes two hosts emitting. |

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
  meson/ninja build for development (`just qemu-build`), and `nix build .#qemu`
  (`just qemu-nix`, recorded commit only) for parity and lab deployment.
  Recipes pick the binary via `QEMU_BIN`, defaulting to the dev build.
  QEMU's meson subprojects are not in the git tree and are pre-fetched by Nix
  so the sandboxed build needs no network. The derivation is `nix/qemu.nix`;
  its configure flags and subprojects reach `just qemu-build` through the dev
  shell, so both builds share one definition.
- The `remus` branch exists only in this machine's `.git/modules/qemu` until
  a fork is published (owner's approval). `.gitmodules` uses the relative
  URL `./qemu` (see pitfalls), so a local clone initialises it with
  `git -c protocol.file.allow=always submodule update --init`; a hosted
  remus needs the URL revisited when the fork is published.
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
  passes. Code: `crates/remus-rig`; `just e2e` runs `remus-rig selftest`.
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
  "cut link after record n"), never placed by wall-clock time.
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

`just e2e` depends on `just lint` and `just test` and adds simulated failover;
it must pass before every commit, and runs outside the Nix sandbox (it needs
`/dev/kvm` and namespaces). `nix flake check` covers lint and unit tests only.
Lab results gate milestones, not commits. Acceptance tests live in
`acceptance/` and are changed in their own commits, so a fix cannot quietly
weaken the test that caught the bug; `just lint` rejects a commit that mixes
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
- **Unbounded output buffering** under overload. Needs backpressure on the guest.
- **ACK durability is primary-loss only.** Simultaneous power loss of both hosts
  can lose acknowledged state. Users of the system must be told this.
- **Standby side effects.** Timers, I/O callbacks or a connected NIC on the paused
  standby can diverge or clobber state.
- **KVM dirty logging misses some writers.** Device writes through mapped buffers
  and processor-side dirty state (dirty ring needs a vCPU exit to flush) must be
  covered at the cut, or the checkpoint silently loses pages. The full-RAM
  comparison oracle exists to catch this.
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
    uncommitted edits. The URL is relative (`./qemu`) because upstream does
    not have the `remus` branch.
  - Nix recurses into nested submodules and fails on any that is not checked
    out, so the `remus` branch drops QEMU's `roms/*` and `libvirt-ci`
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
2. **ACK means "survives primary loss".** The standby ACKs once the checkpoint is
   published in its memory. Simultaneous power loss of both hosts can lose
   acknowledged state, as in Remus. Persisting before ACK is out of scope for v1.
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
8. **Cut policy is a setting**, compared by measurement (TASK-0020):
   - *periodic*: fixed interval, skip if the sender is busy;
   - *when it makes sense*: previous batch ACKed, or dirty volume over a
     threshold, with a minimum gap;
   - *on idle*: when the guest is idle;
   - *on external observation*: only when output is about to leave the guest.
     If nothing has been observed externally, no client depends on the state,
     so no commit is needed (Kemari used this trigger). Every output path
     counts (network now; disk and serial later), or correctness breaks
     silently.
   The default is chosen from measured bandwidth, packet hold time and pause
   frequency.
9. **Prior art is input, not direction** (see Non-goals).
10. **Lab hardware waits** until two local QEMUs fail over correctly on the
    namespace rig (TASK-0019). Fencing latency and the lab are deferred until
    then.
11. **Verdict-changing work merges with `--no-ff`** (proposed during
    TASK-0006, approved by the owner 2026-12-13). A change that alters
    expected verdicts is done on a local branch: the `acceptance/`-only
    commit first, then the code commit, then `git merge --no-ff` onto the
    main branch. This is the one exception to "`just e2e` before every
    commit": branch commits must pass `just lint` (including the
    acceptance-commit rule) but may fail tests; the full gate must pass on
    every first-parent commit of the main branch. The acceptance-commit rule
    judges every commit a merge brings in, and the merge itself by its own
    changes (`git diff-tree --cc`), so an "evil merge" editing `acceptance/`
    with other paths is rejected. Details: `acceptance/README.md`.

## Open decisions

1. **Which existing QEMU pieces the PRD design reuses** (code borrowed into our
   fork, not COLO adopted). Candidates from `docs/prior-art.md`: COLO's cut
   order and receiver staging (`colo_cache`, buffered device blob), `NetQueue`
   and the netfilter attach point for our own epoch-tagged gate, `sch_plug` +
   IFB as a PoC gate/oracle, migration's dirty sync. Decided by spikes and the
   PoC.
2. **Fencing mechanism.** Deferred until local failover works (Decision 10).
   Candidates: switch-port / SDN cut, BMC power-off, lease-based self-fencing.

## Milestones

0. **Spikes and PoC (local only).** Which COLO/migration mechanisms the design
   can borrow; cost of full checkpoints; dirty-logging coverage; then a rough
   RAM-only PoC of checkpoint failover between two local QEMUs, and bandwidth
   per cut policy. Fencing latency on real hardware follows only after this.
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
