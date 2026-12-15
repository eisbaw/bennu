---
id: TASK-0157
title: >-
  Replication stream error means standby lost: go unprotected via the witness,
  never exit holding
status: To Do
assignee: []
created_date: '2026-12-15T06:45:04Z'
labels:
  - mvp
  - availability
dependencies: []
priority: high
ordinal: 154000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. supervisor::send_batch_bounded / send_batch return Err on connection closed or any socket error (verified: 'ship batch N: connection closed', 'ack of batch N: connection closed'), which ends the supervisor with the gate holding. A standby whose receiver crashes, restarts or reboots cleanly sends FIN, so the primary never goes sole: output held, nobody takes over. The rig cuts links before kills, so this path is untested. live_seed writes are unbounded with no sole path. Fix: treat any stream error as 'standby lost' and take the TASK-0136 sole path (hold until granted), including during live_seed.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Journey: kill the standby's receiver with links up (FIN/RST) mid-run and during a live seed: the primary goes unprotected via the witness grant, checker PASS with expect protected no, fault -> next reply recorded; planted 'exit on stream error' gives reply-timeout, red then green
<!-- AC:END -->
