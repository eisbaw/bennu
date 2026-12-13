---
id: TASK-0066
title: 'Witness and local fencing: at most one node serves under partition'
status: To Do
assignee: []
created_date: '2026-12-13T17:56:03Z'
updated_date: '2026-12-13T19:36:21Z'
labels:
  - poc
  - wave-3
dependencies:
  - TASK-0065
  - TASK-0071
ordinal: 66000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD milestone 4 on the local rig, minimal and correct. No unprotected mode in wave 3: the primary releases epoch E only on the standby's ack of E, so a primary that has lost the standby holds its output, and the gate is its self-fence (bounded by TASK-0061). The witness stores (term, holder) and grants term T+1 only to a request carrying T. Before granting, it fences the holder of T through a fence agent in the switch namespace (a switch-port cut, standing in for a switch-port, SDN or BMC fence) and waits for the agent's confirmation; on a fence timeout it fails closed and does not grant. The standby stops its receiver (so it stops acking) before it promotes. On the local rig, fence latency is about 0 and cuts are symmetric; one-way partitions need a separate ingress or egress drop. Finding for PRD open decision 2: for network output the per-epoch ack already acts as a lease; the fence earns its place against delayed or in-flight acks (and later disk writes), not a plain replication cut.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Replication-only partition: the standby is granted and promotes only after the fence; the checker (TASK-0069) gives PASS with no two-emitters; no acked ID lost
- [ ] #2 Delayed-ack plant: after ack K, netem delay on the replication link larger than the detection timeout; the standby promotes while the primary still gets in-flight acks and releases them after the standby's RARP. With the plant (no fence) the delivered frames give FAIL two-emitters primary standby; without it the primary's late frames are dropped at the cut port and the verdict is PASS
- [ ] #3 A primary without a standby ack never releases (the standby is killed and output stops; stated as an outage, with Remus-style degrade parked for wave 4); a standby that cannot reach the witness does not promote
- [ ] #4 The witness restarts after granting T+1 and refuses a second T+1 (persistence shown), or persistence is dropped and the gap stated
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0069: (1) The fence is 'fence <node>' in rig.log, logged after the cut took effect; Rig::fence_node(node) cuts all the node's links then logs it. The fault of a fence run must be a triggered cut: Rig::cut_on_ack(link, K) writes 'link-down <link> after-ack K' (exactly one after-ack per log), at or before the fence, else INVALID kill-trigger-mismatch. A fence agent outside the rig process still has to get its 'fence' line into rig.log. (2) The no-fence delayed-ack plant must log 'fence primary' (so there is an authority change) but no link-down it did not make: delivered frames trust the log's cut windows, so a logged-but-not-done cut would hide the primary's late frames. Then the late frames are delivered and give FAIL two-emitters primary standby (plus outcome-mismatch emitters if the manifest declares an outcome; reply-not-via-promoted if a late frame is the first reply after the fence). (3) Declare each case's outcome in the manifest (Manifest.expect: promoted, emitters, serving); fixtures fence-pass and two-emitters show both shapes. (4) Fenced-primary attempts: 'remus-harness check' prints 'info undelivered-after-kill primary <n>' on stderr; use it to show the plant had something to drop (check::undelivered_after_kill in code). (5) AC3 cases without an authority change (standby killed, witness unreachable) are INVALID no-kill with this checker: see the TASK-0067 note.

forward-carried from TASK-0065: (1) Detection exists: supervisor --heartbeat ADDR --heartbeat-ms N (UDP, own thread, 10 ms in journeys), receiver --heartbeat ADDR --heartbeat-timeout-ms N --vm-dir DIR (50 ms); on timeout the receiver takes its apply lock (no ack from then on), promotes via promote::resident over the standby's supervisor.sock and exits 0. The witness/fence should gate that promotion (e.g. the detector asks the witness before promote::resident), not replace it. (2) A promoted standby acks nothing, so a primary cut off from the standby releases nothing more: the per-epoch ack already acts as a lease for network output (PRD open decision 2); the fence earns its place against acks in flight. (3) Rig kill order for detection runs is kill_node_frozen (freeze QEMU, stamp kill, cut, reap) so the kill precedes the end of heartbeats; a fence run should likewise stamp the fault before the replication link stops carrying heartbeats. (4) Observed promotion: capture::first_rarp after stop_captures -> 'promoted standby rarp <t>' (observe_promotion in poc.rs); the run checks commands.log for no rig promotion command (rig_did_not_promote). (5) The supervisor exits on a broken receiver link (batch ack read fails), so in a replication-only partition the old primary's supervisor dies and its guest stays gated: check whether that is the behaviour TASK-0066 wants or whether the primary must keep running for the witness to decide. (6) Plants that promote before the authority change must keep the guest quiet across it (client hold after ack K), or a straddling reply gives INVALID ack-before-reply-frame.
<!-- SECTION:NOTES:END -->
