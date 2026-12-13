---
id: TASK-0015
title: 'Re-plan: wave 2'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:30Z'
updated_date: '2026-12-13T12:14:36Z'
labels:
  - replan
  - wave-1
dependencies:
  - TASK-0013
  - TASK-0014
ordinal: 15000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Re-plan task — not feature code. Re-invoke phase2-backlog-snowball with: PRD.md, TESTING.md, and the lessons, hyp assessments and notes wave 1 produced. Plan wave 2 to the depth the new knowledge now supports. Write no implementation in this task. Shallow planning of wave 2 now is deliberate: planning ahead of the spike results would manufacture false certainty.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Wave 2 tasks exist in the backlog
- [ ] #2 Wave 2 ends with its own re-plan task unless the project is now firm enough for a full breakdown
- [ ] #3 TESTING.md updated with what wave 1 taught
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0020: next PoC step suggested by the policy measurements: with the output policy the transaction hold is 10.7-15.6 ms (pause 6.7 = stop 1.1 + x-remus-cut 5.0 (device save 3.1) + cont 0.5; ship+ack 4.6), and failover is still ~210-260 ms, almost all the client's 200 ms RTO floor. Under a RAM-heavy guest the hold is transfer-bound (4.6 MB at ~95 MB/s = 49 ms). Candidates, by measured weight: (1) replication throughput/apply on the standby (profile CRC, pwrite, single stream) for RAM-heavy guests; (2) the in-QEMU epoch-tagged egress queue (PRD design) replacing sch_plug + backlog polling; (3) failure detection and fencing (decision 10), since the steady-state numbers are now small next to the RTO-bound failover.
<!-- SECTION:NOTES:END -->
