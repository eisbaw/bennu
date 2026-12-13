---
id: TASK-0051
title: >-
  Hardening wave 2: triage and work the parked hardening tasks against the
  stabilized PoC surfaces
status: To Do
assignee: []
created_date: '2026-12-13T12:34:59Z'
updated_date: '2026-12-13T17:50:02Z'
labels:
  - hardening
  - wave-2
dependencies:
  - TASK-0048
ordinal: 51000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Consolidated hardening block against the surfaces wave 2 stabilized (not PoC-E, which is hardened in wave 3). Triage the parked hardening tasks and TASK-0014: close the obsolete ones, merge duplicates, and work the rest under the DEEP gate.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Every task labelled hardening and parked, plus TASK-0014, has a recorded disposition: obsolete with a reason, merged, or done with a commit
- [ ] #2 Each worked fix that changes behaviour has a check shown red first; the DEEP review gate ran
- [ ] #3 Rig wall time is recorded in run artifacts and stays inside the e2e budget
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Orchestrator 2026-12-13, owner steer (rapid R&D: no hardening, lint does not matter): scope this to TRIAGE ONLY. Record a disposition for every parked hardening task: obsolete (with the reason), merged into another, or carried into wave 3 with a one-line reason why it matters to the next PoC. Fix nothing unless it is a real correctness bug that a wave-3 PoC would trip over; any such fix gets a red-first check. AC2's DEEP gate applies only to fixes actually made.
<!-- SECTION:NOTES:END -->
