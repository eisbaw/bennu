---
id: TASK-0050
title: 'PoC-E: epoch-tagged egress queue in QEMU replacing sch_plug'
status: To Do
assignee: []
created_date: '2026-12-13T12:34:59Z'
labels:
  - poc
  - wave-2
dependencies:
  - TASK-0048
ordinal: 50000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD open decision 1, option B. A netfilter on the guest's tx path that tags each packet with its epoch, holds it, and releases epochs at or below E on ACK. It never purges, is bounded, applies backpressure through sent_cb, and its cut trigger is an event rather than a poll. sch_plug and the gate-check oracle stay as the cross-check: run both and the oracle must agree. Borrow the attach point from filter-buffer, not its semantics (prior art).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The journey passes with the in-QEMU queue as the only gate; gate-check reports no early frame
- [ ] #2 A planted 'release epoch E+1 on ACK E' gives FAIL naming the lost ID
- [ ] #3 Hold and pause compared with the netlink sch_plug gate; patch diffstat recorded; open decision 1 closed or left open with a reason
<!-- AC:END -->
