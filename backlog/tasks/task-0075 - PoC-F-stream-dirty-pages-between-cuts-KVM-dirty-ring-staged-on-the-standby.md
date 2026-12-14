---
id: TASK-0075
title: 'PoC-F: stream dirty pages between cuts (KVM dirty ring), staged on the standby'
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-13T19:35:07Z'
updated_date: '2026-12-14T03:19:54Z'
labels:
  - poc
  - wave-4
dependencies:
  - TASK-0080
ordinal: 75000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner idea, 2026-12-13: trace guest memory writes continuously and squash the trace into cuts, so a cut is small and cuts can be placed freely. Feasible form: KVM dirty ring (per-vCPU ring of dirtied guest pages, filled by Intel PML) drained while the guest runs; a background shipper streams those pages to the standby ahead of the cut. The cut then copies only pages dirtied since the last drain plus device state, and sends an epoch commit marker. Recording each store with its value would need emulation or record/replay (10-100x slower), so it is out of scope. The cut stays the unit of correctness and output commit is unchanged: replies are released only on the cut's ACK. The standby must stage streamed pages per epoch and apply them only on commit, never into the RAM file before it (otherwise a failover activates a torn state). Shipper policy: hold back hot pages (rewritten often) to limit bandwidth amplification; send cold pages early. Dirty-ring traps: entries can sit in CPU buffers until a vCPU exits (the cut forces one); QEMU's own writes (e.g. virtio-net receive) land in QEMU's bitmap, not the ring, and must be merged; reset the ring before reading pages. PRD stage 3 (concurrent capture). Concept figure: docs/poc-figures/poc-f-streaming-poster.svg.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 hyp records thresholds and falsify-if before measuring: hold under the RAM-writer workload, bandwidth amplification against PoC-C/D', standby staging memory, pause
- [ ] #2 The journey passes with streaming on; the existing debug cross-check (full compare) reports zero missed pages, including virtio-net receive writes
- [ ] #3 Planted 'apply streamed pages before commit' plus a kill mid-epoch gives a named failure (torn generation or wrong-generation oracle), shown red then green
- [ ] #4 Measured (a few runs) against the current system on the txn and RAM-writer workloads: hold, pause, bytes per epoch, amplification; recommendation recorded
- [ ] #5 Retention tau is a setting; tau >= the cut interval (send nothing before the cut) reproduces today's bytes per epoch and hold within noise (regression anchor against PoC-C/D')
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
<!-- SECTION:NOTES:END -->
