---
id: TASK-0175
title: >-
  Drawn witness blips heal on a client ack: a slow ack's lease read during the
  blip deadlocks the run
status: To Do
assignee: []
created_date: '2026-12-16T02:34:33Z'
labels:
  - hardening
  - rig
dependencies: []
priority: medium
ordinal: 171000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by TASK-0155 (eval-fused-kv-m8192-100m-ls*, seed 1). The seed's schedule cuts primary-wit and standby-wit on ack 1 and restores them on acks 3 and 4. On a 100 Mbit replication link the kv workload's acks take over 50 ms (126 ms seen), so the supervisor reads the lease before it releases (TASK-0158); the witness is cut, so the reply is held, ack 2 never comes, the restore never fires, and the client times out (exit 1, 'lease-failed ... connection timed out' every 1.3 s). By design a held reply waits for the witness (PRD decision 15 limits); the rig's schedule must not make the witness's return depend on that reply. Also: at 100 Mbit the kv workload's steady replication (about 0.5-1 MB per cut) exceeds the link, so acks stay slow.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 witness blips in a drawn schedule heal on time (or on an event that does not need a released reply); eval-fused-kv-m8192-100m-ls2 seed 1 no longer times out on a held reply
<!-- AC:END -->
