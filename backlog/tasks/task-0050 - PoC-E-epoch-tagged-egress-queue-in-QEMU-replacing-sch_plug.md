---
id: TASK-0050
title: 'PoC-E: epoch-tagged egress queue in QEMU replacing sch_plug'
status: To Do
assignee: []
created_date: '2026-12-13T12:34:59Z'
updated_date: '2026-12-13T12:39:27Z'
labels:
  - poc
  - wave-2
dependencies:
  - TASK-0048
ordinal: 50000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD open decision 1, option B, scoped to the queue plus an event-driven cut trigger: a netfilter on the guest's tx path that tags each packet with its epoch, holds it, releases epochs at or below E on ACK, and never purges. A bound with sent_cb backpressure is a separate wave-3 task, unless it falls out of this one cheaply. sch_plug stays only in observe-only mode; the switch capture and the receiver's ack times are the oracle, never QEMU's own release events. Borrow filter-buffer's attach point, not its semantics. Check whether the rig's NIC path could bypass a netfilter (vhost).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The journey passes with sch_plug in observe-only mode (never blocks); gate-check judges from receiver ack times and the switch capture; planted queue-passthrough gives early-frame (proves the queue is on the path)
- [ ] #2 Planted 'release E+1 on ACK E', armed while the client holds after K-1, kill fires on ack K: FAIL missing-id K plus gate-check early-frame
- [ ] #3 A cut trigger that drops the event is caught by the stall watchdog; the e2e crash point from TASK-0048 passes with the in-QEMU gate
- [ ] #4 Measurement (outside the gate): hold and pause against the netlink sch_plug gate; patch diffstat; open decision 1 closed, or left open with a reason
<!-- AC:END -->
