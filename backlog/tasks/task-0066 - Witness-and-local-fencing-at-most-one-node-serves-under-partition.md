---
id: TASK-0066
title: 'Witness and local fencing: at most one node serves under partition'
status: To Do
assignee: []
created_date: '2026-12-13T17:56:03Z'
updated_date: '2026-12-13T18:01:19Z'
labels:
  - poc
  - wave-3
dependencies:
  - TASK-0065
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
