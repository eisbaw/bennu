---
id: TASK-0048
title: 'Journey: crash-point sweep on the composed system'
status: To Do
assignee: []
created_date: '2026-12-13T12:34:58Z'
labels:
  - journey
  - wave-2
dependencies:
  - TASK-0045
  - TASK-0046
ordinal: 48000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Gap 4. Uses the composed system: x-remus-cut, output policy as the supervisor default, resident standby, netlink gate. Kill the primary at named points: mid-cut, mid-transfer, after the standby commits and before it ACKs, after the ACK and before release. Also kill the receiver mid-apply, then promote (redo). Each point is event-triggered from a supervisor or receiver log line. Make output the supervisor default here.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Every named crash point gives PASS (about 3 runs each); the standby always activates a whole generation
- [ ] #2 The output policy is the supervisor default and the existing journeys keep their expected verdicts
- [ ] #3 One crash point is in just e2e
<!-- AC:END -->
