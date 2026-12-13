---
id: TASK-0022
title: 'PoC-C: PRD stage-2 cut and receiver in the QEMU fork'
status: To Do
assignee: []
created_date: '2026-12-12T23:31:11Z'
updated_date: '2026-12-13T10:23:11Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0024
  - TASK-0021
  - TASK-0017
ordinal: 22000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The PRD design proper, in the fork, kept as small as PoC-A2 and PoC-B allow. Primary: one QMP-triggered cut that parks vCPUs, saves device state to memory, then does the final dirty sync (after device save, since saving can dirty RAM; include QEMU's own bitmap for device writes, per docs/prior-art.md), copies the marked pages into one sealed batch, swaps to a clean bitmap and resumes; a sender streams the batch; no new cut while one is in flight. The dirty bitmap replaces PoC-A2's full compare; nothing else about the batch format or the supervisor has to change. Receiver: whichever of PoC-A2 (outside QEMU) or PoC-B (in-QEMU load) the PoC-B assessment picked; either way stage against the named parent, publish whole, ACK after publication, vCPUs never run before promotion. Gate: sch_plug (TASK-0023); our own epoch-tagged netfilter is a follow-up, not part of this task. The cut trigger is a QMP command so any policy (TASK-0020) can drive it. Built-in cross-check: in a debug mode every cut also runs PoC-A2's compare and fails loudly, naming the guest address, if a page differs that the bitmap did not mark (missed write). The reverse (marked but equal) is normal and counted. Depends on TASK-0017 for which dirty-tracking mode to use. Timebox: 4 days; if exceeded, record what blocked and stop.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker PASS over repeated seeded runs (count recorded); planted 'ACK before publication' and 'release before ACK', each with an event-triggered kill inside its window, yield FAIL naming the lost ID
- [ ] #2 Planted 'clear one dirty bit before the copy' is caught by the compare cross-check and by the full-state oracle, each naming the guest address
- [ ] #3 Restored standby state matches an independent capture at the same cut (full-state oracle), over repeated cuts under the transaction workload
- [ ] #4 Primary pause per cut measured, shown to exclude network transfer and to scale with dirty pages, not RAM size (set against PoC-A2 and PoC-B); patch diffstat recorded
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0024 (PoC-A2 measured, 3 runs, loaded host): pause p50 11.5 ms = stop 1.0 + tc block 2.6 + device-only save to postmigrate 6.3 (QEMU own 5 ms; file: URI, query-migrate/query-status polling) + cont 1.2; the 8-thread page compare (4.3 ms here, 15-25 ms if the guest touched all 128 MiB, since untouched RAM is a tmpfs hole) runs concurrently with the save, so it is not on the critical path today. Batch 0.52 MB p50 of which ~330 KB is the device stream and ~200 KB of that is ROM/BIOS RAM blocks re-sent every cut (x-ignore-shared skips only shared blocks). Ship 1.9 ms, standby stage+commit+apply+ack 5 ms, cut-to-release 19 ms, hold p50 40 ms (now mostly waiting for the next 50 ms tick), failover 238-266 ms of which 210-232 ms is the client first retransmit at the 200 ms RTO floor; promote itself (redo 2.3 + load 8 ms) is ~11 ms. Levers for PoC-C, in order: (1) save device state to memory inside QEMU and drop the migration state machine + polling (the 6 ms); (2) the dirty bitmap replaces the compare and the 128 MiB shadow is needed only for the debug cross-check (delta::sync_changed is that cross-check, ready to call); (3) skip unchanged non-shared RAM blocks (ROMs) in the device stream to halve the batch. Reusable as is: delta.rs batch format and receiver.rs run_delta/redo_latest (an outside-QEMU receiver costs ~5 ms per batch), supervisor --epochs/--reference for the full-state oracle on a resumed cut, acceptance/oracle.expected. The gate tc spawns (block 2.6 ms + release) are the next fixed cost (H-4ab51b6f).
<!-- SECTION:NOTES:END -->
