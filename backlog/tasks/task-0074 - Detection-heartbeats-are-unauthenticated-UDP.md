---
id: TASK-0074
title: 'Detection: heartbeats are unauthenticated UDP'
status: To Do
assignee: []
created_date: '2026-12-13T19:23:44Z'
updated_date: '2026-12-14T23:28:03Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
priority: low
ordinal: 74000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Any datagram 'hb <seq> <t>' to the standby's replication address resets the detector (TASK-0065); seq is parsed but not checked for order or source. On the rig only the supervisor sends; in the lab a stale or spoofed sender could hold off promotion. Options: check the source address and that seq increases, bind the heartbeat to the replication connection's peer.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The detector ignores heartbeats from another source or with a non-increasing seq, shown by a unit test
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium. With TASK-0141 (tunnel, listeners bound to its address) the source is authenticated; what is left here is the sequence check in AC 1. Note: since TASK-0124 a datagram that does not parse is ignored and does not reset the timeout (the loop recomputes its wait from the last heartbeat), so junk cannot hold off detection; a well-formed 'hb' line still can.

Fable backlog refinement 2 (2026-12-15): low. The source check goes to TASK-0141 (tunnel) and, with the witness as second detector (TASK-0150), a forged heartbeat would have to reach both the standby and the witness inside the tunnel. What is left is a unit-tested sequence check; do it when the heartbeat format is next touched (TASK-0150 changes it).
<!-- SECTION:NOTES:END -->
