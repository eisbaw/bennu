---
id: TASK-0084
title: Fused x-bennu-cut is exercised in e2e only by poc-c-unchecked
status: Done
assignee: []
created_date: '2026-12-13T21:17:32Z'
updated_date: '2026-12-13T23:05:39Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 84000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0080: the fused stop/cut/resume path is taken only without the cross-check, reference copy, RAM copy, crash point or cut plant. Most journeys and every crash point run cut-checked, so they take the unfused path. The fused retry-after-failure path (VM left stopped, unfused retry, cont) has no test.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A failed fused cut is retried and the run passes (planted fail-after-clear without the cross-check)
- [ ] #2 A crash point on an unchecked run
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Covered by TASK-0083's poc-c-production (failed fused cut retried, no cross-check). AC2 (crash point on an unchecked run) not done: crash points need --keep-ram, which unfuses the cut.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Closed as merged into TASK-0083 (one production-path journey; COMPASS).
<!-- SECTION:FINAL_SUMMARY:END -->
