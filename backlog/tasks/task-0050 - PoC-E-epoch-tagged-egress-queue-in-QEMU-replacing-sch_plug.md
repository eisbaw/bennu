---
id: TASK-0050
title: 'PoC-E: epoch-tagged egress queue in QEMU replacing sch_plug'
status: To Do
assignee: []
created_date: '2026-12-13T12:34:59Z'
updated_date: '2026-12-13T15:31:51Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0054: with the queue in QEMU the cut trigger is an event, but output stays the default policy: keep policy::DEFAULT the single place, and keep the quiet-guest runs (oracle runs, kill-mid-ship) pinned to periodic.
forward-carried from TASK-0047: every PoC journey now ends with a device-state compare at promotion (acceptance/devstate.ignore). A netfilter in QEMU adds vmstate only if you register some; if the queue's state lands in the device stream, either it must equal on the standby after load or it needs an ignore entry with a fixture (one field per entry, no wildcards). The supervisor's device-state blob is located with oracle::section_fields_at; the dev-field plant assumes exactly one 'serial' section.

forward-carried from TASK-0048: (1) just crash-sweep runs the five crash points (mid-cut, mid-transfer, after-commit, after-ack, mid-apply) against the composed system; rerun it once the egress queue replaces sch_plug: the hooks are in the supervisor and receiver, not the gate, so they carry over, but after-ack 'ACK marked, epoch not released' must map to the queue's release. (2) Points are reached by releasing a client held after ack K under the output policy; the queue's trigger must still cut on the held reply, or every crash run becomes INVALID crash-point-not-reached (that is the intended loud failure). (3) The rig does not check that the held cut is the one carrying reply K+1, only that it is the first cut after arming; with the event-driven queue confirm no other output (ARP, retransmit) gets cut first. (4) crash-* runs copy RAM per cut and after redo: do not take hold or failover numbers from them.
<!-- SECTION:NOTES:END -->
