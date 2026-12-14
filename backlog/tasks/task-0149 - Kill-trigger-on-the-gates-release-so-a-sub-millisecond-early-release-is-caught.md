---
id: TASK-0149
title: >-
  Kill trigger on the gate's release, so a sub-millisecond early release is
  caught
status: To Do
assignee: []
created_date: '2026-12-14T22:30:41Z'
updated_date: '2026-12-14T23:28:03Z'
labels:
  - hardening
  - wave-5
dependencies: []
priority: low
ordinal: 147000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The release-on-send plant (TASK-0128) is not caught under random loss on the rig: TCP recovers a lost segment in 1-5 ms on the veth link, the reply leads its batch's commit by about 1 ms, and the kill on client ack K lands 2-10 ms after the ack (hyp H-df235dc7, 6 of 6 uncaught at 5% loss; caught 6 of 6 with 25 ms each way). A trigger that kills the primary the instant the gate releases epoch E (from gate.log or the queue), before the standby's ack of E is seen, would catch any release ahead of the ack whatever the link.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 weather-loss-5-kill-release-on-send gives FAIL missing-id in 3 of 3 with the new trigger
- [ ] #2 The honest weather-loss-5-kill still PASSes with it
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): low. The release-on-send plant has a biting case (weather-wan-loss-kill-release-on-send, FAIL 6 of 6), so output commit under loss is not untested; this closes the sub-millisecond blind spot on a fast link only.
<!-- SECTION:NOTES:END -->
