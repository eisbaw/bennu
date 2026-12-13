---
id: TASK-0050
title: 'PoC-E: epoch-tagged egress queue in QEMU replacing sch_plug'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:34:59Z'
updated_date: '2026-12-13T17:04:07Z'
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
- [x] #1 The journey passes with sch_plug in observe-only mode (never blocks); gate-check judges from receiver ack times and the switch capture; planted queue-passthrough gives early-frame (proves the queue is on the path)
- [x] #2 Planted 'release E+1 on ACK E', armed while the client holds after K-1, kill fires on ack K: FAIL missing-id K plus gate-check early-frame
- [x] #3 A cut trigger that drops the event is caught by the stall watchdog; the e2e crash point from TASK-0048 passes with the in-QEMU gate
- [x] #4 Measurement (outside the gate): hold and pause against the netlink sch_plug gate; patch diffstat; open decision 1 closed, or left open with a reason
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Fork: net/filter-remus.c (epoch-tagged hold list, release <=E, never purge, no vmstate, X_REMUS_OUTPUT_HELD event on the first held packet of an epoch, x-remus-release, x-remus-queue query, planted passthrough and release-ahead); x-remus-cut advances the epoch on success; filter-dump gets a host-clock option so emission is stamped before the queue in realtime.
2. Rig: third QMP monitor for the gate; gate_io Driver::Queue; rig installs sch_plug observe-only (release_indefinite) plus filter-dump and filter-remus; supervisor --gate queue (default for cut capture), event-driven output trigger, stall watchdog from the queue's own backlog.
3. Oracle: acks evidence from the receiver's own ack stamps; gate-check judges early-frame against them; emit frames from the QEMU dump.
4. Scenarios: poc-e-queue-passthrough, poc-e-release-ahead; PoC-C/D/crash on the queue; measure -plug variants; poc-d-output-plug.
5. Branch per decision 11: acceptance commit, fork + gitlink commit, merge --no-ff. crash-sweep, measurements, PRD open decision 1.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0054: with the queue in QEMU the cut trigger is an event, but output stays the default policy: keep policy::DEFAULT the single place, and keep the quiet-guest runs (oracle runs, kill-mid-ship) pinned to periodic.
forward-carried from TASK-0047: every PoC journey now ends with a device-state compare at promotion (acceptance/devstate.ignore). A netfilter in QEMU adds vmstate only if you register some; if the queue's state lands in the device stream, either it must equal on the standby after load or it needs an ignore entry with a fixture (one field per entry, no wildcards). The supervisor's device-state blob is located with oracle::section_fields_at; the dev-field plant assumes exactly one 'serial' section.

forward-carried from TASK-0048: (1) just crash-sweep runs the five crash points (mid-cut, mid-transfer, after-commit, after-ack, mid-apply) against the composed system; rerun it once the egress queue replaces sch_plug: the hooks are in the supervisor and receiver, not the gate, so they carry over, but after-ack 'ACK marked, epoch not released' must map to the queue's release. (2) Points are reached by releasing a client held after ack K under the output policy; the queue's trigger must still cut on the held reply, or every crash run becomes INVALID crash-point-not-reached (that is the intended loud failure). (3) The rig does not check that the held cut is the one carrying reply K+1, only that it is the first cut after arming; with the event-driven queue confirm no other output (ARP, retransmit) gets cut first. (4) crash-* runs copy RAM per cut and after redo: do not take hold or failover numbers from them.

Implementation (branch task-0050-queue): fork commits b35015c69a (filter-dump x-host-clock) and f0ae815502 (net/filter-remus.c, QAPI x-remus-release/x-remus-queue/X_REMUS_OUTPUT_HELD, x-remus-cut queue-epoch); superproject 99f0693 acceptance, d9a878d code+gitlink, receiver log fix.
Gotchas:
- For a netdev, guest output is queue=rx, not tx (QEMU names direction from the netdev). rx filters run tail to head: dump added first, filter-remus with position=head, so the dump sees every frame before the queue takes it.
- filter-dump stamps QEMU_CLOCK_VIRTUAL + creation second: useless against host events; x-host-clock added. Its maxlen must equal the switch capture snaplen (256) or frame ids differ.
- object-add needs the type in qapi/qom.json ObjectType; command returns must be structs.
- The epoch advances only when x-remus-cut succeeds (last step), so the supervisor's retried cut closes it once.
- Release-ahead plant first passed later frames of the released filling epoch straight through: missing-id count depended on kill latency. Now the queue holds everything; the supervisor waits until the reply is held in E+1 before the planted release: deterministic one missing-id.
- Passthrough plant as a full journey had a K-dependent number of missing-ids; it is a gate-only measure run instead (no failover).
- receiver.log lines from two threads interleaved (writeln! = several writes); fixed with one write per line.
- No vmstate registered: devstate.ignore unchanged; device-state compare at promotion passes in every queue journey.
Forward note 3 (TASK-0048) checked: in all 18 reached crash-sweep runs the held epoch carried exactly one emitted frame, the guest's TCP reply K+1 (no ARP or retransmit cut first).

Gates: nix develop -c just e2e exit 0 on d9a878d's tree (42 checks) and on the branch tip cd9c70c (42 checks; merge 79cb95d has the same tree). One intermediate e2e failed twice in 'capture attribution' (hyp H-421da0a2): root cause the cut window ending at the link-up stamp taken after tc returned; fixed in cd9c70c. just crash-sweep (n=3, queue gate): first run 19/21 (receiver.log interleaved lines, fixed in cf79edc), rerun 21/21 as expected. Red: acceptance commit 99f0693 alone fails gate_fixtures (bad-evidence-acks, early-frame-standby-ack). Measurement (host load ~73/48 cores, not trustworthy in absolute terms): hold p50 txn queue 21.5/22.2 ms vs plug 16.2/19.0 on the quieter seed pairs; release call 1.3-2.8 ms vs 0.26-0.4; hyp H-bc63db94 falsified (conf 0.7). PRD decision 14 closes open decision 1: the queue is the gate for the fork's cut, for design not speed. Fork patch: 2 commits, +434/-4 (filter-remus.c 259 lines).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
filter-remus (fork) gates every fork-cut PoC run: epoch-tagged hold, x-remus-cut closes epochs, x-remus-release, X_REMUS_OUTPUT_HELD trigger, x-remus-queue watchdog; sch_plug observe-only; gate oracle judges the switch capture against the standby's acks. Plants passthrough and release-ahead bite; blind trigger caught by the watchdog; crash sweep 21/21. Queue hold is a few ms longer than netlink sch_plug on a loaded host (QMP release round trip). Follow-ups TASK-0061 (bound/backpressure, wave-3), TASK-0062, TASK-0063 (parked).
<!-- SECTION:FINAL_SUMMARY:END -->
