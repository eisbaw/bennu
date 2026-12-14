---
id: TASK-0081
title: 'PoC-J: packet journal on the standby, failover below the TCP retransmit floor'
status: To Do
assignee: []
created_date: '2026-12-13T20:42:26Z'
updated_date: '2026-12-14T00:03:11Z'
labels:
  - poc
  - wave-4
dependencies:
  - TASK-0080
  - TASK-0066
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0080: baseline for later PoCs is target/poc-policies/t80-after2 (bennu-rig policy-report now has save, seal and ship+ack p50 columns). The receiver ACKs on the committed redo record ('committed E' on the wire and in receiver.log; a separate 'applied E' line follows the apply). Batch headers carry '<raw|xor> <dev-crc32c>'; the device state ships as an XOR delta against the parent's (about 270 bytes instead of 79 KB on txn). The pause floor is now the device save (virtio-net's 1024-queue arrays, TASK-0082) plus the vCPU register sync and vm_stop/vm_start, not the pipeline. Fused x-bennu-cut (resume) is used only without the cross-check (TASK-0084).

COMPASS 2026-12-13: injecting and re-emitting is an authority question (a second emitter), and the target must include fence latency. So this task runs after TASK-0066, judged by two-emitters against a fence decided by project code.

forward-carried from TASK-0066: re-emission must come strictly after the fence: in the fence journeys the order fence < grant < promotion is guaranteed by the fence agent logging before confirming (rig.log 'fence primary' precedes the RARP). Timing on the rig from the fault: fenced 56-73 ms, granted 58-75, RARP 110-240, next reply 213-835 (client RTO steps). The 'acked' vocabulary is pinned in acceptance/FORMATS.md 'Vocabulary' (stored, committed, acked, applied, released); add 're-emitted' there. fence-delayed-ack shows a primary releasing an epoch after the standby promoted (ack in flight): a re-emitting standby and that late release would both carry epoch E's frames, which is why the fence must hold before any re-emission.
<!-- SECTION:NOTES:END -->
