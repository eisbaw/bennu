---
id: TASK-0061
title: Bound the in-QEMU egress queue and backpressure the guest via sent_cb
status: To Do
assignee: []
created_date: '2026-12-13T16:09:11Z'
updated_date: '2026-12-14T13:06:01Z'
labels:
  - poc
  - wave-3
dependencies: []
ordinal: 61000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The filter-remus queue is unbounded. Bound it and backpressure the guest through sent_cb. Trap (net/net.c filter_receive_iov, qemu_send_packet_async_with_flags): a filter that returns 0 means 'pass on or deliver', which is exactly plant_passthrough. So 'keep the packet with sent_cb and return 0' both holds and delivers it, an early release. It needs a small fork change in net.c so a filter can return a distinct 'queued' result that reaches the sender as 0 without delivering. Shares the stalled-standby scenario with TASK-0066 and TASK-0067.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The bound is one constant with its reason
- [ ] #2 Planted 'unbounded' (the filter ignores the bound) with a stalled standby and a busy guest: the watchdog names held-bytes above the bound
- [ ] #3 Planted no-sent-cb-on-drain: the guest's tx never resumes after the standby comes back; caught by asserting 'tx resumed within X ms' from x-remus-queue (the survival checker cannot see it)
- [ ] #4 The gate oracle stays PASS while over the bound (it would catch a return-0 leak as early-frame)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0050: filter_remus_receive_iov returns the size and drops sent_cb; to backpressure, return 0 when over the bound and keep the packet with sent_cb (net/net.c then stops the NIC's tx until qemu_net_queue flush calls it). qemu_netfilter_pass_to_next at release passes sent_cb NULL. The watchdog reads x-remus-queue held-bytes.

forward-carried from TASK-0049: under the default output-bg a background cut also closes epochs while nothing is held; an empty epoch still needs its x-remus-release (one epoch in flight). A bound/backpressure design should not assume every epoch holds frames.

Fable consult 2026-12-14: a cheaper first option is tail drop above a byte bound in filter-bennu (a frame that never leaves cannot violate output commit; guest TCP reads it as congestion). No net.c change, avoids the return-0 trap. Costs: deviates from the PRD's 'apply backpressure' wording (owner decision), UDP/ARP lost outright, recovery after a stall costs an RTO where sent_cb backpressure is lossless. Falsifier: stall the standby under kv; held bytes stay bounded, guest recovers within 1-2 RTOs.

Owner decision 2026-12-14: tail drop above a byte bound, not sent_cb backpressure ('drop packets -- they will be retransmitted'). Owner context: the guest will likely run WireGuard, so from the host every guest frame is UDP; drops are recovered by the inner TCP inside the tunnel. The PRD's 'apply backpressure' wording is superseded for this queue.
<!-- SECTION:NOTES:END -->
