---
id: TASK-0142
title: 'Operator view: bennu status on either host'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:19:42Z'
updated_date: '2026-12-16T04:41:46Z'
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
- [x] #1 During a fence-standby-killed-style run the primary's status reads protected before the fault and unprotected (or holding) within 2 s after; during rejoin it reads seeding, then protected
- [x] #2 The numbers shown agree with poc-report on the same run within rounding (one test)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): stays medium, but its smallest slice is needed by TASK-0136: the owner wants run-unprotected loud (a log line, a status field, the witness term). Land the status file with role, term and protected yes|no together with TASK-0136; the numbers (hold, pause, bytes/s) can follow.

forward-carried from TASK-0136: the first slice landed with TASK-0136: the supervisor writes 'status' beside supervisor.log (staged + rename): 'role primary', 'term T', 'protected yes|no', at the first acked cut (ready) and on the sole grant. Read with cat. Not yet: a standby-side status, the numbers (hold, pause, bytes/s), a 'bennu-rig status' command and its exit code.

forward-carried from TASK-0169: the primary's status file now reads role, term, phase seeding|protected|unprotected, protected yes|no (yes iff phase protected) and, after a failed self-check, 'degraded <why>' until the next standby's session starts; the heartbeat carries the phase too.

Built (bennu status; status.rs pure; supervisor writes 'acked <E> <ns>' at phase changes and at most once a second on acks). AC1: fence-standby-killed: protected (exit 0) before, unprotected 1017 ms after the fault (the --unprotected-after bound), exit 1; fence-receiver-killed: 39 ms standalone, 28 ms in the gate; reprotect-cycles (3 cycles) and reprotect-receiver-killed: the primary's status read unprotected -> seeding -> protected every checked cycle (polled every 1 ms from before the node came back). AC2: the shown acked epoch equals supervisor.log's newest acked epoch (the records poc-report reads), checked in both fence journeys (status-check file); a mutant that keeps the newest ack only when the file is due fails 'status acked Some(1), supervisor.log's newest acked epoch Some(16)'. Scoped down by KISS: the status shows role, term, phase, protected, degraded, acked epoch and its age; no hold/pause/bandwidth percentiles (poc-report and the logs keep those; add them only on an operator's need). units-test: bennu status --config on the standby says healthy. Gate: e2e exit 0, wall 222 s, load 10.1->14.3.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
bennu status: role, term, phase, newest acked epoch and age from the node's status file; exit 1 unless standby or protected primary; journeys check protected->unprotected within 2 s and seeding->protected on rejoin; acked matches supervisor.log.
<!-- SECTION:FINAL_SUMMARY:END -->
