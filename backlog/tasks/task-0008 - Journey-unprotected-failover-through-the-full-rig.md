---
id: TASK-0008
title: 'Journey: unprotected failover through the full rig'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
labels:
  - journey
  - wave-1
dependencies:
  - TASK-0004
  - TASK-0005
  - TASK-0006
ordinal: 8000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
End-to-end check that the infrastructure fits together before any checkpoint code exists. Boot the guest in the primary namespace, run the client, kill the primary, and confirm the harness reports the expected failure (no standby, so the connection is lost). File rough edges found as tasks; tentative oddities go to hyp.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 One just recipe runs the whole scenario from a seed and prints the harness verdict
- [ ] #2 Verdict is FAIL with a clear reason (no reply after kill), and is reproducible from the seed
- [ ] #3 Friction found during the walk is filed (tasks or hyp entries)
<!-- AC:END -->
