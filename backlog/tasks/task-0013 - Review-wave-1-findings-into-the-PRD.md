---
id: TASK-0013
title: Review wave-1 findings into the PRD
status: To Do
assignee: []
created_date: '2026-12-12T22:35:29Z'
updated_date: '2026-12-13T12:14:35Z'
labels:
  - review
  - wave-1
dependencies:
  - TASK-0008
  - TASK-0010
  - TASK-0016
  - TASK-0017
  - TASK-0018
  - TASK-0019
  - TASK-0020
  - TASK-0021
  - TASK-0022
  - TASK-0023
  - TASK-0024
ordinal: 13000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Bring the spike and PoC outcomes together before planning more. Update PRD decisions, pitfalls and staged design with what the spikes and PoC showed; move superseded text to the rejected/deferred table. Fencing stays an open decision, deferred until local failover works (PRD Decision 10). Produce a short recommendation of the direction to take next, with the solution options considered. No implementation.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Every spike's hyp assessment is reflected in the PRD or explicitly left open with a reason
- [ ] #2 Open decisions list matches reality (closed ones moved to Decisions)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0006: TESTING.md lists 'a reply after the kill came from the primary's node' as FAIL, but any frame from the primary after the kill already fails the INVALID precondition; acceptance/FORMATS.md v1 reports it as INVALID primary-emitted-after-kill and uses FAIL reply-not-via-promoted for replies via any other non-promoted node. Fold into TESTING.md if agreed.

forward-carried from TASK-0020 (for the PRD): decision 8 measured (hyp H-51135aef): default = cut on external observation (output), with the plug's own backlog as trigger and a stall watchdog. 'When it makes sense' as written degenerates without pipelining (the supervisor only decides once the previous batch is acked, so the dirty-volume arm never decides); measured as 'cut 10 ms after each release' it ships 2-2.5x periodic on an idle guest. On-idle needs a host-side idle signal (vCPU thread schedstat) and is no better than periodic on hold. The output policy's cost is one checkpoint per transaction and, under a RAM-heavy guest, 1.2-1.4x periodic's bandwidth (squash keeps the batch at the working set). The netlink gate driver (0.4 ms/epoch vs 8-14 ms with tc spawns) is what makes per-output cuts affordable; the PRD's in-QEMU egress queue would also remove the 0.5 ms backlog poll.
<!-- SECTION:NOTES:END -->
