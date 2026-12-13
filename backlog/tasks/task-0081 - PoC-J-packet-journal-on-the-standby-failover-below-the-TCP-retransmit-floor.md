---
id: TASK-0081
title: 'PoC-J: packet journal on the standby, failover below the TCP retransmit floor'
status: To Do
assignee: []
created_date: '2026-12-13T20:42:26Z'
labels:
  - poc
  - wave-4
dependencies:
  - TASK-0080
ordinal: 81000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From the Fable review. Failover is bounded by the client's TCP retransmit timer (200 ms floor, then 600 ms steps). (a) Ingress journal: mirror client-to-guest frames to the standby (tc mirred on the rig) into a short ring, and inject the ones after the last committed epoch into the promoted guest. Over-replay only produces duplicate frames, which TCP drops. (b) Egress: put epoch E's held frames into batch E; after the fence, the promoted standby re-emits the frames of the last committed epoch, so the client does not wait for its own retransmit. Emission must come strictly after the fence or kill. Control: the same journeys with the client's rto_min lowered (ip route ... rto_min 5ms) expose the intrinsic failover time, as a measurement only; the judged path keeps a stock client.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Falsifiable target: kill -> next reply p50 under 150 ms with a stock client (a few runs), against today's 0.24-0.30 s; the rto_min control run recorded alongside
- [ ] #2 Planted 'inject or re-emit before the kill or fence' gives FAIL two-emitters or promoted-before-kill, shown red then green
- [ ] #3 Every acked ID survives; no duplicate effect in the guest's store (the duplicate-frame argument holds), checked by the checker and the query
<!-- AC:END -->
