---
id: TASK-0061
title: Bound the in-QEMU egress queue and backpressure the guest via sent_cb
status: To Do
assignee: []
created_date: '2026-12-13T16:09:11Z'
updated_date: '2026-12-13T17:45:38Z'
labels:
  - wave-3
  - poc
dependencies: []
ordinal: 61000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
filter-remus (TASK-0050) holds every guest packet without a bound and returns the packet size, so the NIC never waits: a stalled standby grows QEMU's memory without limit (PRD pitfall 'Unbounded output buffering'). Keep sent_cb for packets over a byte/packet bound and return 0, call it when a release drains below the bound; never drop.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A planted stalled standby (receiver that never acks) with a busy guest: the queue stays at or under its bound and the guest's tx stalls instead (QMP x-remus-queue shows it)
- [ ] #2 After the standby resumes, every held packet leaves in order and the gate oracle PASSes
- [ ] #3 The bound is one constant with its reason
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0050: filter_remus_receive_iov returns the size and drops sent_cb; to backpressure, return 0 when over the bound and keep the packet with sent_cb (net/net.c then stops the NIC's tx until qemu_net_queue flush calls it). qemu_netfilter_pass_to_next at release passes sent_cb NULL. The watchdog reads x-remus-queue held-bytes.

forward-carried from TASK-0049: under the default output-bg a background cut also closes epochs while nothing is held; an empty epoch still needs its x-remus-release (one epoch in flight). A bound/backpressure design should not assume every epoch holds frames.
<!-- SECTION:NOTES:END -->
