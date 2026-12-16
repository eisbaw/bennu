---
id: TASK-0173
title: 'Promotion tail: device-state load takes 370-520 ms under load'
status: To Do
assignee: []
created_date: '2026-12-15T22:31:46Z'
updated_date: '2026-12-16T01:20:30Z'
labels:
  - mvp
  - perf
dependencies: []
priority: high
ordinal: 169000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
COMPASS review 2026-12-16 (549de2d). The standby's device-state load at promotion takes 370-520 ms at host load ~100+ (hyp E-297ee2da) and broke the rig's 250 ms promotion bound in three evals; for milestone 5 (p99 failover) this tail matters more than any p50 work. Record a hyp with a falsifier first (e.g. 'the tail persists with the standby QEMU pinned and its memory pre-faulted'), then find where the time goes (QMP load path, page faults on device memory, BQL waits).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 hyp recorded with falsifier and evidence; device-load p99 at load ~100 before/after the chosen fix (~20 runs), or a falsified hypothesis with the cause named
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0172: e2e now runs the timed journeys (poc-c-production among them) one at a time after a 4-wide pool; gate run 8 (load ~90, our own busy loops) still missed the 250 ms bound: last heartbeat -> RARP 261 ms.
<!-- SECTION:NOTES:END -->
