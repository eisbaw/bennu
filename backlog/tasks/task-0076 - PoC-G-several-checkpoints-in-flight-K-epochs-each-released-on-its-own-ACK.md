---
id: TASK-0076
title: 'PoC-G: several checkpoints in flight (K epochs), each released on its own ACK'
status: To Do
assignee: []
created_date: '2026-12-13T20:09:08Z'
updated_date: '2026-12-13T20:42:28Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Deferred to wave 5 (Fable review): it helps mainly on delayed links (WAN, lab). Variant to try: K=2 in flight with squash-on-queue.
<!-- SECTION:NOTES:END -->
