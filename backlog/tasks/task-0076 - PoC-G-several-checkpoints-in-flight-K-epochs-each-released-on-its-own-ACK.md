---
id: TASK-0076
title: 'PoC-G: several checkpoints in flight (K epochs), each released on its own ACK'
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-13T20:09:08Z'
updated_date: '2026-12-14T01:44:58Z'
labels:
  - poc
  - wave-5
dependencies: []
ordinal: 76000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Generalization dial 1. Today K = 1: no new cut is shipped and released while the previous epoch is unACKed. With K > 1, epochs E, E+1, ... E+K-1 are shipped back to back, the standby stages each separately and applies them strictly in order, and the gate releases epoch E on ACK E. This helps long or slow links (WAN, ~1 GbE, the lab), where one round trip plus a large batch dominates the hold. filter-remus already tags packets with epochs, so it fits. Invariants: apply strictly in parent order; ACK E only after E and all its parents are applied; a failover activates the newest whole epoch. Interacts with TASK-0075 (streaming) and the standby's staging memory.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 K is a setting; K = 1 reproduces today's hold and bytes within noise (regression anchor)
- [ ] #2 Planted 'ACK E+1 before E is applied' or 'release E+1 on ACK E', with a kill while both are in flight, gives a named FAIL (missing ID or wrong generation), shown red then green
- [ ] #3 A sweep of K (1, 2, 4) on a link with added delay (netem, e.g. 0, 5, 20 ms RTT) and the txn and RAM-writer workloads gives hold and throughput per setting; staging memory recorded
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Fable variant: K=2 in flight, squash-on-queue. 1. hyp first. 2. acceptance commit: gate log '<t> inflight <K>' (rule: block E while E-K unreleased), fixtures, journey/gate expected for pocg-inflight (PASS) and pocg-release-next (FAIL missing-id). 3. Supervisor --inflight K: K=1 unchanged code path; K>1 sends without waiting, an ack thread feeds a channel, acks are handled while waiting for the next cut; the cut waits while K are in flight, so later output squashes into the filling epoch (the dirty bitmap and the open epoch are the queue). Plug holds up to K closed epochs. Plant release-next: on ack E also release E+1. Receiver: staged bytes per commit (socket queue); journal replay bound from the K-th ancestor. 4. Journeys: periodic 1 s cuts, 1.2 s one-way delay on the primary's replication egress, so E+1 is in flight at ack E. 5. Sweep K=1,2 on the shaped links. 6. merge --no-ff, e2e, push.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Deferred to wave 5 (Fable review): it helps mainly on delayed links (WAN, lab). Variant to try: K=2 in flight with squash-on-queue.
<!-- SECTION:NOTES:END -->
