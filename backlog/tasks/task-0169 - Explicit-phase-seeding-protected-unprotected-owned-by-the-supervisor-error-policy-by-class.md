---
id: TASK-0169
title: >-
  Explicit phase (seeding, protected, unprotected) owned by the supervisor;
  error policy by class
status: To Do
assignee: []
created_date: '2026-12-15T19:46:35Z'
labels:
  - tidy
dependencies: []
priority: medium
ordinal: 166000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. Consumers infer the phase from parent == 0, held == 0 or first. Make it explicit, carried in the heartbeat and status; live seed the only seed on the node path (a stopped whole-RAM seed costs ~3x guest RAM on tmpfs and heap). Classify errors at the top of supervisor::run: standby-lost -> unprotected via the witness; primary-lost -> exit; evidence or self-check -> degrade and report (today the stall watchdog, log write errors, epoch equality checks and a dirty ROM block all exit holding).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 No held==0/parent==0 phase inference left on the shipping path; a planted self-check failure degrades and reports instead of exiting with the gate holding
<!-- AC:END -->
