---
id: TASK-0075
title: 'PoC-F: stream dirty pages between cuts (KVM dirty ring), staged on the standby'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T19:35:07Z'
updated_date: '2026-12-14T23:29:52Z'
labels:
  - poc
  - wave-4
dependencies:
  - TASK-0080
priority: low
ordinal: 75000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner idea, 2026-12-13: trace guest memory writes continuously and squash the trace into cuts, so a cut is small and cuts can be placed freely. Feasible form: KVM dirty ring (per-vCPU ring of dirtied guest pages, filled by Intel PML) drained while the guest runs; a background shipper streams those pages to the standby ahead of the cut. The cut then copies only pages dirtied since the last drain plus device state, and sends an epoch commit marker. Recording each store with its value would need emulation or record/replay (10-100x slower), so it is out of scope. The cut stays the unit of correctness and output commit is unchanged: replies are released only on the cut's ACK. The standby must stage streamed pages per epoch and apply them only on commit, never into the RAM file before it (otherwise a failover activates a torn state). Shipper policy: hold back hot pages (rewritten often) to limit bandwidth amplification; send cold pages early. Dirty-ring traps: entries can sit in CPU buffers until a vCPU exits (the cut forces one); QEMU's own writes (e.g. virtio-net receive) land in QEMU's bitmap, not the ring, and must be merged; reset the ring before reading pages. PRD stage 3 (concurrent capture). Concept figure: docs/poc-figures/poc-f-streaming-poster.svg.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 hyp records thresholds and falsify-if before measuring: hold under the RAM-writer workload, bandwidth amplification against PoC-C/D', standby staging memory, pause
- [x] #2 The journey passes with streaming on; the existing debug cross-check (full compare) reports zero missed pages, including virtio-net receive writes
- [x] #3 Planted 'apply streamed pages before commit' plus a kill mid-epoch gives a named failure (torn generation or wrong-generation oracle), shown red then green
- [x] #4 Measured (a few runs) against the current system on the txn and RAM-writer workloads: hold, pause, bytes per epoch, amplification; recommendation recorded
- [x] #5 Retention tau is a setting; tau >= the cut interval (send nothing before the cut) reproduces today's bytes per epoch and hold within noise (regression anchor against PoC-C/D')
- [ ] #6 A sweep of tau (e.g. 0, 5, 20 ms, and >= the cut interval) and of the background-cut interval B (e.g. 1 s, 10 s) on the txn and RAM-writer workloads gives the hold vs bytes-per-second curve, including the first reply after a silence; one adaptive heuristic is placed on that curve
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Pre-ship rounds on the dirty bitmap (no dirty ring). Fork: x-bennu-preship (running VM): dirty sync, snapshot-and-clear the shared block, per-page countdown (k<=3 clean rounds, the 2-bit counter), returns the cold pages' index file; pages still pending are added to the next cut. Supervisor: --preship R,k under output/output-bg, rounds anchored on the last cut (tau = k*R; tau >= cut interval ships nothing early), pages read from its RAM mapping and sent as a 'preship <E>' message; raw pages only. Receiver: stages preship pages per epoch in memory, merges them under the batch at its commit (one redo record), never into the RAM file before; crash point mid-preship (old generation) and planted --preship-apply-early (torn). Eval/silence modifiers -tau<ms>, -b<s>; sweep on -1g for kv and the RAM writer (and walk for silence) against fused/xlz4; hyp registered before measuring; compare with sim.py.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner framing (2026-12-13): the stream is a layer with a retention policy, which turns latency against bandwidth into a continuum. Each dirty page is held for a retention time tau before it is sent, and a rewrite inside tau squashes it and restarts the clock. tau = infinity means nothing is sent before the cut, which is exactly today's PoC-C/D' (perfect squash, bursty, least bytes), so the layer can never do worse than today. tau = 0 is immediate streaming (lowest hold, most bytes). tau can be set per page or region, or adapted from how hot a page is, link load, or output waiting (e.g. drop to 0 when a reply is held). Device state per cut is small and out of the question. The trace itself (dirtied page addresses) is negligible next to the page contents it describes.

CORRECTION (owner, 2026-12-13): tau = infinity would mean 'never sent' (never in sync), which is wrong. Effective retention is min(tau, time to the next cut): every page dirty at a cut must ship with that cut, or the checkpoint is inconsistent. Today's PoC is tau >= the cut interval. Amortizing hot-page churn over long periods (e.g. 10 s) therefore needs long epochs. Under the output policy every held reply forces a cut, so long epochs exist only while the guest emits nothing, and there the background-cut interval B (1 s today, TASK-0049) is the dial: larger B amortizes more churn but gives a larger burst, which the first reply after the silence pays (TASK-0049: 442 vs 175 ms). Two dials, both bounded by output: tau (when within an epoch a page ships) and B (how long a silent epoch lasts).

Re-scoped after the Fable review: build on the existing dirty bitmap as pause-free pre-ship rounds (2-bit hot counter per page, tau = k rounds), not the dirty ring. This host has no PML, so the ring costs a write-protect fault per hot page. Start rounds from a dirty-byte budget. Add guest work rate as a metric: a slowdown above 5% falsifies it. Do it after the speed cycle.

forward-carried from TASK-0080: baseline for later PoCs is target/poc-policies/t80-after2 (bennu-rig policy-report now has save, seal and ship+ack p50 columns). The receiver ACKs on the committed redo record ('committed E' on the wire and in receiver.log; a separate 'applied E' line follows the apply). Batch headers carry '<raw|xor> <dev-crc32c>'; the device state ships as an XOR delta against the parent's (about 270 bytes instead of 79 KB on txn). The pause floor is now the device save (virtio-net's 1024-queue arrays, TASK-0082) plus the vCPU register sync and vm_stop/vm_start, not the pipeline. Fused x-bennu-cut (resume) is used only without the cross-check (TASK-0084).

COMPASS: measure with the realistic writer (TASK-0087) as well as the RAM writer.

forward-carried from TASK-0077: page encodings (--pages xlz4) compose with streaming only if each streamed page is XORed against the version the standby holds at that moment; the standby decodes against its RAM file before commit, which assumes the previous apply ended. A streamed page applied out of that order would make the XOR base wrong, silently (TASK-0098).

forward-carried from TASK-0076: --inflight K exists (shipping path only). With one synchronous client no cut overlaps, so K gives nothing on the eval workloads; streaming would need its own overlap. Shaped-link eval modifiers -1g/-1g5/-1g20 (TASK-0101) are the cheap way to make bytes cost on the rig.

Landed on branch task-0075-pocf: hyp 7564178 (before code), acceptance b2d923a, fork qemu 5c0ba845 (x-bennu-preship, pushed to qemu-bennu bennu), code 28cafcc, results a98a2f6, merge ed3a873.
Design: dirty bitmap, not the ring. x-bennu-preship on the running VM: dirty sync + snapshot-and-clear of the shared block, per-page countdown (K=1..3 clean rounds; a byte per page, the 2-bit counter in spirit), due page indices to a file; pending pages ride in the next cut, which clears the countdowns. Supervisor --preship R,K: rounds anchored on the last cut (so tau >= cut interval ships nothing early), due pages read from the RAM mapping after QEMU cleared their bits (a racing write re-dirties them), sent as 'preship <E>'. Receiver stages per epoch in memory and folds them under batch E at commit (delta::merge_staged; batch wins) -> one redo record, redo/promotion unchanged. Eval/silence modifiers -tau<ms> (R=tau/2, K=2), -b<s>; silence -1g, -kv, -checked.
AC planted: crash-mid-preship-apply-early (receiver --plant preship-apply-early, killed with 58 pages of E staged and written early): activated 15 = expected, RAM oracle names 33 pages, outcome torn (red). crash-mid-preship: activated 15, RAM and device equal, outcome whole, checker PASS (green). Cross-check: silence-bg-walk-4s-tau20-checked, 4 background epochs with ~1400 pre-shipped pages each, missed 0 in every epoch.
Results: eval/comparison.md PoC-F section. Steady client: 0-1.2% pre-shipped, tau2000 = today's bytes/hold within noise. Silence walk B=10: first hold 367-393 -> 86-164 ms (tau 50-200); B=1 70-78 -> 42-66; kv B=10 104-147 -> 41-95; RAM writer no gain. Guest work: walk/kv within 1%, RAM writer -2..-4.5% (tau50). Model cliff not reachable (K=2, 2-5 ms rounds). Verdict: not dominated; a setting, off by default; B stays 1 s.
Gotchas: (1) the crash journey must keep the client held until the point (a released client cuts every ~190 ms there, so no page ever comes due); (2) nix develop fetches the recorded qemu commit from the remote when nothing outside qemu/ is dirty: push the fork branch before running recipes; (3) host load 75-111 made 12/39 eval runs fail on the 50 ms detector (false promotion, 250 ms bound), including runs without pre-ship; (4) one false promotion showed committed 142 after self-promoted 141: hyp H-174fae63 (detector drops its apply lock on return); (5) perl s||| with | in the pattern wrote at offset 0 again: use Edit/python.
Filed: TASK-0106 (staging off the commit path: 70-100 ms at B=10), TASK-0107 (xlz4 composition), TASK-0108 (main-thread rounds, unbounded staging, fence path).

Gate on merge ed3a873: nix develop -c just e2e exit 0, 263 tests, selftest 64 checks (crash-mid-preship added), 32 replays reproduced; rig run about 7.8 min (05:29-05:37) at load 25-50. Pushed qemu bennu (5c0ba845) then master (ed3a873).
AC notes: #2 by silence-bg-walk-4s-tau20-checked (cross-check over all RAM, client traffic included: missed 0 in every epoch, ~1400 pre-shipped pages per background epoch) and crash-mid-preship PASS. #4 measured on kv and the RAM writer (owner's steer replaced txn), recommendation in eval/comparison.md. #6 left open: tau 5/10/50/200/2000 and B 1/10 s swept, but no adaptive heuristic was placed on the curve (candidate from the data: tau 50 ms only while silent, i.e. rounds only after the first background interval passes with nothing held).

Fable backlog refinement 2026-12-14: proposed close as parked: pre-ship is a setting, off by default, and not in the MVP. AC 6 (tau/B sweep, adaptive heuristic) only matters if silence-then-burst workloads show up on a real link.

Closed 2026-12-15 as done to the extent measured (owner decision). Unmet parts are superseded: pause target met for txn by TASK-0082 (2.4-3.0 ms), encodings by TASK-0111/0146, pre-ship heuristics stay opt-in per pruning round 5. Open remainders, if needed, get their own small tasks.
<!-- SECTION:NOTES:END -->
