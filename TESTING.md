# Testing and grounding

How this project knows it is wrong. Read [PRD.md](PRD.md) first: invariants,
metrics and the test layers are defined there; this file says what counts as
passing and how each check is shown to bite.

## Acceptance signal

The one end-to-end check that means "it works":

> A client holds one TCP connection to the guest and issues numbered
> transactions; the guest stores each before replying (in RAM for the
> RAM-only PoCs; `fsync` once disks are in scope). The primary is killed
> (local rig: `SIGKILL` + link-down; lab: power pull) at an event-triggered
> point. The **same connection** gets its next successful reply from the
> promoted standby, and **every transaction ID the client saw acknowledged** is
> present in the **promoted node's** data, as reported by querying the
> promoted guest.

Pass/fail is decided by the client's own log plus rig evidence, never by
anything QEMU reports. Latency (failure → next reply) is recorded on every run;
the sub-second target is judged only on lab runs.

### Verdicts

The checker returns one of three verdicts. "The kill" is the authority
change: the rig's kill of the primary, or a fence of it (its switch ports
cut while it keeps running).

- **INVALID**: a precondition failed, so the run proves nothing. Preconditions:
  the kill happened (primary PID gone, links down, per rig log), or the
  fence was logged after a cut triggered by ack K; at least K IDs were
  acknowledged before the kill; after a kill no packet left the primary's
  node (switch capture). Any frame from a killed primary's node after the
  kill, a reply included, means the kill failed: INVALID, not FAIL. A
  fenced primary may keep trying to send: those frames are dropped at the
  cut port and reported as information only.
- **FAIL**: preconditions held and the system broke a rule: an acknowledged ID
  is missing from the promoted node; the connection reset, closed or timed out
  (the client never reconnects); no node was promoted; a node without
  authority (a standby that was not promoted) emitted after the kill
  (`unpromoted-node-emitted`); the first reply after the kill came via a
  node other than the promoted one; a node promoted itself before the kill,
  as the rig saw it (its RARP or a `query-status` poll, never its own
  report: `promoted-before-kill`); two nodes delivered the guest's frames
  in turn (`two-emitters`, judged on delivered frames only, using the cut
  windows of the rig log); or the outcome the manifest declared for the
  case (promoted node, emitters, serving node) did not happen
  (`outcome-mismatch`).
- **PASS**: preconditions held, every acknowledged ID is present on the promoted
  node, and the next reply arrived on the same connection via the standby's
  uplink.

### Avoiding false passes

- Each run boots fresh guests, and transaction IDs carry a per-run nonce, so
  leftovers from an earlier run cannot satisfy the checker.
- The checker queries the promoted node (identified by the rig manifest) for
  the IDs it holds, never the killed primary. Once disks are in scope: never
  read a killed primary's disk, since after SIGKILL the host page cache keeps
  writes a real power loss would lose.
- Only the local rig shares one clock between client and rig log; lab timing
  needs one capture point or synchronised clocks.

## Good vs bad, observable

| Good | Bad (a test must fail) |
|---|---|
| Every client-acknowledged transaction survives failover. | Any acknowledged ID missing on the promoted node. |
| Restored checkpoint equals an independent capture at the same boundary: all RAM and CPU/device state (plus logical disk once disks are in scope). | Any byte differs, even if the guest boots and serves. |
| After a crash at any named crash point, the standby activates a whole generation (old or new). | Standby refuses to start, or starts with mixed state. |
| At most one node emits guest traffic at any time. | Switch capture sees guest packets from both. |
| A failing run reproduces from its saved artifacts. | Same seed gives a different verdict or failure class. |

## Negative feedback (gates)

| Gate | Runs | Blocks |
|---|---|---|
| `just lint` (Nix, shell, Rust, acceptance-commit rule, QEMU `checkpatch.pl` on the fork commits; Signed-off-by not judged, it is the owner's to add) | every commit | nothing: reports what to fix (PRD decision 11) |
| `just test` (unit + single-host integration) | every commit | commit |
| `just e2e` (test plus the local namespace rig; the recipe still runs lint first) | every commit | commit |
| `nix flake check` (lint + unit only; no KVM in the sandbox) | on demand | nothing |
| Lab runs | nightly / milestone | milestone |

`just e2e` has a time budget, set when the Justfile is written and recorded
there; exceeding it is a bug to fix, not a reason to drop checks.

A green `just e2e` says nothing about fencing latency, real network takeover or
real power loss. Only the lab measures those.

## Prove the check bites

A check that has never failed has not been shown to work. Each oracle or gate
comes with a deliberately broken input, and the test asserts the **specific
reason** it fails (the missing ID, the differing address or field), never just
a non-zero exit. Otherwise a crashed harness or a rig that never came up would
"pass" a negative fixture.

- **Acceptance checker:** a fake that loses the last acknowledged ID gives
  FAIL naming the ID. A fake that resets the connection gives FAIL naming
  the reset. A no-op kill gives INVALID, and so does a run with zero acks
  before the kill.
- **Full-state oracle:** a byte flipped **in the live guest** is reported with
  its guest address; a changed device field is reported by name. Capture,
  restore into a second QEMU, recapture: the two must compare equal. Every
  entry in the ignore-list (e.g. kvmclock/TSC noise) lives in `acceptance/`
  with a reason, and a fixture shows that a field not on the list still fails.
- **Oracle independence:** RAM is captured through a path other than QEMU's
  RAM-save code (host-side read of a file/memfd memory backend, or
  `dump-guest-memory`) (disk later via `qemu-img compare`), so a bug in the
  migration path cannot hide itself. Device state only reachable via vmstate
  is a named blind spot, backed by guest-visible checks (RAM checksum,
  counters, timer continuity).
- **Emitter detector:** a planted two-emitter run is flagged by the switch
  capture.
- **Guest server / PoC:** a variant that replies before the standby has ACKed
  the checkpoint holding the transaction must give FAIL naming the lost ID.
- **Rig:** an unprotected failover (no standby) yields FAIL with reason "no
  promoted node" after K acks (negative control). A stock QEMU live migration
  from the primary to the standby namespace during the workload yields
  PASS (positive control: proves network takeover and the PASS path without
  any project code).
- Later planted bugs from PRD "Test methodology" (early release, DMA bypass,
  unfenced promotion) are added as the corresponding code exists.

Planted-bug fixtures live in `acceptance/` and run with the gate, so a later
change that blinds an oracle fails loudly.

## Failure artifacts

Every e2e run writes one directory: seed, schedule, QEMU binary identity
(`$QEMU_BIN --version`, resolved path), guest image hash, kernel version, rig parameters, client
log, rig log, switch captures and verdict. A recipe replays a run from that
directory alone.

## Wave 1 scope

Wave 1 builds infrastructure, runs spikes and RAM-only PoCs of the
checkpoint protocol (PRD "Measured in wave 1"). Its grounding is the rig and
oracles themselves (the negative and positive controls above), a planted bug
per PoC (early release, ACK before publication, dropped page, cleared dirty
bit), and spikes that end in a hyp assessment with linked evidence and
thresholds recorded before measuring.

## Lessons by wave

(Appended by each wave's re-plan task.)

### Wave 1

- **Plants must name their victim, and be triggered exactly.** An
  early-release plant only bites if the kill fires on the exact ack K inside
  the window (client hold plus an armed supervisor). With any other trigger
  the checker returns INVALID `kill-trigger-mismatch`, which is correct but
  proves nothing.
- **Liveness bugs pass the survival checker.** A held reply that is never
  released is lost liveness, not lost output, so the checker says PASS. A
  blinded cut trigger is caught only by the supervisor's stall watchdog.
  Plants for liveness bugs must assert on the watchdog report, not on the
  verdict.
- **Check an oracle on a cut the guest resumes from.** Comparing only the
  final cut, after which the guest never runs again, hid a compare placed
  after `cont`, because later batches repaired the tear. The reference copy
  is now taken at a cut that resumes.
- **QEMU and the guest relearn things on their own, which masks bugs.** A
  missing `announce-self` is hidden whenever the guest sends anything: the
  guest's own ARP, or a retransmit of the reply the checkpoint released. A
  missing-announce plant needs a quiet guest and a query inside its ARP-probe
  window.
- **Mutation testing earned its keep.** The QA mutations found three
  untested branches in the delta path (page order, a one-sided device field,
  redo picking a generation). Run a few mutants on every new oracle.
- **Capture fidelity is a rig precondition.** Checkpoint streams dropped
  capture frames until the replication segment used MTU 9000 and a 32 MiB
  capture ring.
- **PoC scale:** about 3 runs per cell, ranges not distributions; no soaks
  (owner steer). The e2e gate gets one PASS journey plus one biting plant
  per PoC.

### Wave 2

- **The survival checker cannot see a wrong generation.** A mutant whose
  redo picked the older committed batch got checker PASS; only the
  activated-generation check (expected E, activated E-1) caught it. Crash
  points judge the generation and the RAM and device oracles, not the
  verdict alone.
- **A cross-check that advances on failure is blind.** The shadow moved
  with every `x-remus-cut`, including a failed one, so a cut that lost
  its dirty bits looked clean. The shadow now models the standby and
  advances only by applying a sealed batch. Name a quiet victim page:
  later batches repair the noisy ones.
- **Judge the gate from outside it.** The gate oracle reads the switch
  capture against the standby's own ack stamps, never the queue's release
  events; planted passthrough and release-ahead queues both give
  `early-frame` that way.
- **A test fixture can rewrite what is tested.** `-no-reboot` in the
  machine arguments turned a reboot test into a QEMU shutdown; the reboot
  action is set at runtime. The device-state re-save on a loaded, never-run
  standby made QEMU re-read kvmclock and moved the promoted guest's clock;
  the first compare runs found it (fixed in the fork), not an ignore entry.
- **Timestamps and logs must be atomic and taken at the right moment.**
  `receiver.log` lines from two threads interleaved (`writeln!` is several
  writes), failing crash-sweep runs; one write per line fixed it. A link-up
  stamp taken after `tc` returned ended the cut window late and made the
  capture check flaky.
- **Pin the cut policy a run depends on.** Under the output default a
  quiet guest never cuts: runs that need cuts while quiet pin periodic,
  and runs that must not cut while quiet (crash points) pin plain output,
  or a background cut reaches the point first. Unpinned, they stall with
  a named "no <word> line", shown red.
- **Say how a pre-registered rule passed.** output-bg became the default
  by the rule registered before measuring, but one clause held only
  through its min..max overlap allowance (a fixed working set at T=4 s was
  slower). Record that in the assessment and the PRD, not just "supported".
