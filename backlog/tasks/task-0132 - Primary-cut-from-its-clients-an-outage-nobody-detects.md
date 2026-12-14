---
id: TASK-0132
title: 'Primary cut from its clients: an outage nobody detects'
status: To Do
assignee: []
created_date: '2026-12-14T21:54:59Z'
updated_date: '2026-12-14T22:21:05Z'
labels:
  - wave-4
dependencies: []
priority: medium
ordinal: 130000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Partition matrix (TASK-0067, partition-client-cut): with the primary's client link cut and the replication link up, heartbeats, acks and the probe all flow, so the standby never detects and the client times out (FAIL reply-timeout, declared). Decide whether takeover on client-path loss is in scope (a client-side reachability signal to the witness, or a probe from the standby's uplink to the client segment) and build it or record the decision in the PRD.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Decision recorded in PRD open decisions
- [ ] #2 If in scope: partition-client-cut declares a promotion and passes
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium: a dead uplink on the primary is a common real fault. Cheapest candidate if in scope: the supervisor watches the uplink's carrier (and optionally pings the gateway) and steps down by stopping heartbeats; the witness and fence path is unchanged.
<!-- SECTION:NOTES:END -->
