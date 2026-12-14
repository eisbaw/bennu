---
id: TASK-0072
title: >-
  Detection: heartbeat that reflects guest liveness, not only the supervisor
  process
status: To Do
assignee: []
created_date: '2026-12-13T19:23:37Z'
updated_date: '2026-12-14T11:57:55Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
ordinal: 72000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The detector's heartbeat comes from a supervisor thread (forward-carried from TASK-0065). A QEMU that hangs or dies while the supervisor lives keeps heartbeats going: on the rig, heartbeats were sent up to 66 ms after the primary's QEMU was frozen (kill-to-last-heartbeat-sent-ms in poc-detect runs). The supervisor does exit on QMP EOF, so a dead QEMU is caught; a hung one (SIGSTOP, deadlock) is not. Options: tie each heartbeat to a QMP round trip or to cut progress; a journey that freezes QEMU without cutting links and expects promotion.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A journey with the primary QEMU frozen and links up shows the outcome (promotion or a named blind spot) in journey.expected
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0113: the detector's ICMP confirm step refuses up to 3 claims in a row while the primary's kernel answers (detect::PROBE_MAX_REFUSALS), so a hung supervisor/QEMU on a live kernel is detected ~200 ms after its last heartbeat instead of 50 ms. A progress check here could replace that cap.
<!-- SECTION:NOTES:END -->
