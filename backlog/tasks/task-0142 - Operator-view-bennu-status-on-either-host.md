---
id: TASK-0142
title: 'Operator view: bennu status on either host'
status: To Do
assignee: []
created_date: '2026-12-14T22:19:42Z'
updated_date: '2026-12-14T23:28:06Z'
labels:
  - mvp
dependencies:
  - TASK-0137
priority: medium
ordinal: 140000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Today the state of a protected guest is read from supervisor.log, receiver.log, gate.log and the witness state file by rig code. An operator needs one command. Each node keeps a small status file (or answers on a unix socket), written at state changes and about once a second: role (primary, standby, sole holder, seeding, fenced), term, newest epoch cut / acked / applied, age of the last ack, hold p50/max and pause p50 over the last interval, bytes per second on the link, held and dropped frames (x-bennu-queue), last detection or claim event. 'bennu-rig status' prints it; exit code non-zero when unprotected. A QMP passthrough is not needed. No metrics stack, no TUI.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 During a fence-standby-killed-style run the primary's status reads protected before the fault and unprotected (or holding) within 2 s after; during rejoin it reads seeding, then protected
- [ ] #2 The numbers shown agree with poc-report on the same run within rounding (one test)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): stays medium, but its smallest slice is needed by TASK-0136: the owner wants run-unprotected loud (a log line, a status field, the witness term). Land the status file with role, term and protected yes|no together with TASK-0136; the numbers (hold, pause, bytes/s) can follow.
<!-- SECTION:NOTES:END -->
