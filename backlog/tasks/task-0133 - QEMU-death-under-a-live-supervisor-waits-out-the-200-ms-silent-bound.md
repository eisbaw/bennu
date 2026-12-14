---
id: TASK-0133
title: QEMU death under a live supervisor waits out the 200 ms silent bound
status: To Do
assignee: []
created_date: '2026-12-14T21:55:02Z'
labels:
  - wave-4
  - hardening
dependencies: []
ordinal: 131000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Partition matrix (TASK-0067, partition-qemu-dies): when the primary's QEMU is SIGKILLed the supervisor exits on its broken QMP socket, heartbeats stop, the primary kernel answers the probe, and the claim waits the 200 ms silent bound: fault -> promoted 214-244 ms against 66-123 for a power pull. The supervisor could send a last heartbeat saying QEMU is gone (or keep heartbeating with a dead flag) so the standby claims at once.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 partition-qemu-dies fault -> detected under 60 ms in 3 runs
- [ ] #2 A planted supervisor that reports a live QEMU as dead is caught (spurious claim refused or fenced, never two emitters)
<!-- AC:END -->
