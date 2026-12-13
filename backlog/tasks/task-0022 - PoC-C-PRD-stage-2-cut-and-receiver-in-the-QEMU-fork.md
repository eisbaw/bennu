---
id: TASK-0022
title: 'PoC-C: PRD stage-2 cut and receiver in the QEMU fork'
status: To Do
assignee: []
created_date: '2026-12-12T23:31:11Z'
updated_date: '2026-12-12T23:42:51Z'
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
