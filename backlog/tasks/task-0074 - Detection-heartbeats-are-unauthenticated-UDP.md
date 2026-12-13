---
id: TASK-0074
title: 'Detection: heartbeats are unauthenticated UDP'
status: To Do
assignee: []
created_date: '2026-12-13T19:23:44Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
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
