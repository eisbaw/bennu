---
id: TASK-0075
title: 'PoC-F: stream dirty pages between cuts (KVM dirty ring), staged on the standby'
status: To Do
assignee: []
created_date: '2026-12-13T19:35:07Z'
labels:
  - poc
  - wave-4
dependencies: []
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
<!-- AC:END -->
