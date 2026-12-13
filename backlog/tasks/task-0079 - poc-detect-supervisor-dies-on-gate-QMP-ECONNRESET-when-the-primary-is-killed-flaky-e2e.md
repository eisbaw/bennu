---
id: TASK-0079
title: >-
  poc-detect: supervisor dies on gate QMP ECONNRESET when the primary is killed
  (flaky e2e)
status: To Do
assignee: []
created_date: '2026-12-13T20:19:29Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
ordinal: 79000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Seen once in 2 e2e runs on a3ab854's tree (TASK-0071, a docs/.gitmodules-only change; rerun passed 46/46). The selftest step 'failure detection: the standby's detector promotes on lost heartbeats' failed: 'poc-detect: supervisor ended: exited exit status: 1: bennu-rig supervise: error: gate QMP: QMP read: Connection reset by peer (os error 104)', while the client and promotion completed (killed after ack 12 of 135, promoted from checkpoint 15). In detect mode the supervisor holds the primary's gate QMP (gate_io.rs Driver::queue); a read that races the primary's SIGKILL returns ECONNRESET instead of EOF and is fatal. Log kept in the TASK-0071 scratchpad (e2e-part1.log).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The supervisor treats the primary's gate QMP closing (EOF or ECONNRESET) after the kill as the end of the primary, not an error
- [ ] #2 just e2e passes poc-detect in 20 consecutive runs
<!-- AC:END -->
