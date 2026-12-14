---
id: TASK-0081
title: 'PoC-J: packet journal on the standby, failover below the TCP retransmit floor'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T20:42:26Z'
updated_date: '2026-12-14T00:51:33Z'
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
- [x] #1 Falsifiable target: kill -> next reply p50 under 150 ms with a stock client (a few runs), against today's 0.24-0.30 s; the rto_min control run recorded alongside
- [x] #2 Planted 'inject or re-emit before the kill or fence' gives FAIL two-emitters or promoted-before-kill, shown red then green
- [x] #3 Every acked ID survives; no duplicate effect in the guest's store (the duplicate-frame argument holds), checked by the checker and the query
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Rig: journal link (standby-jrn veth) + tc mirred of client-up ingress into it. 2. Fork: x-bennu-cut 'frames' carries the closing epoch's held frames (before the device state); batch header gets a frames field; the redo record keeps them. 3. Receiver: journal thread (AF_PACKET ring on jrn); after the grant and promotion, re-emit the promoted epoch's frames on the uplink and inject journaled frames since the parent's ack into the tap. Plant: re-emit on commit (before any fence) -> FAIL two-emitters. 4. Journeys pocj-isolate (PASS), pocj-early-reemit (FAIL two-emitters), eval-pocj-{txn,kv}[-rto5]; fault = all primary links cut on ack K, witness fences, grants. 5. Measure, eval table, FORMATS vocabulary, PRD.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0080: baseline for later PoCs is target/poc-policies/t80-after2 (bennu-rig policy-report now has save, seal and ship+ack p50 columns). The receiver ACKs on the committed redo record ('committed E' on the wire and in receiver.log; a separate 'applied E' line follows the apply). Batch headers carry '<raw|xor> <dev-crc32c>'; the device state ships as an XOR delta against the parent's (about 270 bytes instead of 79 KB on txn). The pause floor is now the device save (virtio-net's 1024-queue arrays, TASK-0082) plus the vCPU register sync and vm_stop/vm_start, not the pipeline. Fused x-bennu-cut (resume) is used only without the cross-check (TASK-0084).

COMPASS 2026-12-13: injecting and re-emitting is an authority question (a second emitter), and the target must include fence latency. So this task runs after TASK-0066, judged by two-emitters against a fence decided by project code.

forward-carried from TASK-0066: re-emission must come strictly after the fence: in the fence journeys the order fence < grant < promotion is guaranteed by the fence agent logging before confirming (rig.log 'fence primary' precedes the RARP). Timing on the rig from the fault: fenced 56-73 ms, granted 58-75, RARP 110-240, next reply 213-835 (client RTO steps). The 'acked' vocabulary is pinned in acceptance/FORMATS.md 'Vocabulary' (stored, committed, acked, applied, released); add 're-emitted' there. fence-delayed-ack shows a primary releasing an epoch after the standby promoted (ack in flight): a re-emitting standby and that late release would both carry epoch E's frames, which is why the fence must hold before any re-emission.

Landed on master as merge e588e33 (branch task-0081-pocj: 84c3c97 acceptance, da571a8 code + qemu 8d6dccdee31 'x-bennu-cut frames', 9ded7b0 results). Gate on the merge: nix develop -c just e2e exit 0, 250 unit tests, selftest 58 checks, replays reproduced.

Results (eval/comparison.md, 3 seeds each, loaded host): pocj fault -> next reply txn 78.3/91.4/80.9 ms, kv 85.9/86.3/77.3 ms (p50 about 83 ms); fused (kill, no witness) 221-224; fenced (same fence path, no journal) 216-221. Control rto_min 5 ms: pocj-rto5 68-84, fused-rto5 68-140. hyp H-c24468ec supported 0.8. Split from the fault: detected about 47, fenced 51, granted 52, cont 67-70, RARP 69-72, re-emitted/injected about 9 ms after the RARP, next reply about 1 ms after injection. Each run re-emitted 1 frame and injected 5.

Red then green: pocj-early-reemit (plant: re-emit a committed batch's frames before its ack, armed after ack K-2) gives FAIL two-emitters (reason two-emitters primary standby ...); pocj-isolate gives PASS with the rig checks fence < RARP, fence < the standby's first guest frame of the run, granted < re-emitted <= injected. Both in the e2e selftest.

Design notes / gotchas: (1) the fault is isolation (all primary links cut in one tc batch, QEMU keeps running), not a kill: a kill plus a fence breaks the checker's one-authority-change rule, and only one rig-log line may carry after-ack (one-trigger), so cut_links tags only the first link-down. (2) A frame mirrored off a veth carries an offloaded (partial) TCP checksum; written to the tap as is the guest drops it, so the journal recomputes IPv4/TCP/UDP checksums. (3) Held frames in filter-bennu carry the vnet header and may need the host checksum: the fork strips the header and runs net_checksum_calculate; GSO frames are skipped with a warning. (4) Injection writes to the tap with an AF_PACKET socket (transmit on a tap = delivered to QEMU); re-emission sends on the standby's uplink veth, bypassing br0. (5) Replay bound = the receiver's 'committed <parent>' stamp: the cut of E follows the primary's read of that ack (one batch in flight). Under-replay only costs a retransmit. (6) The rto_min control uses 'ip route replace <net> dev up ... rto_min 5ms' in the client namespace before the client connects.

Filed: TASK-0096 (drop the test-only resave on promotion, parse frames before cont), TASK-0097 (lab mirror, journal-link loss, replay bound), both hardening,wave-4,parked.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-J built and measured: client frames mirrored to a standby journal and injected, each epoch's held frames carried in its batch and re-emitted, both only after the fence, grant and promotion. Fault -> next reply 77-91 ms (p50 about 83 ms) with a stock client against about 220 ms; rto_min 5 ms control lands on the same numbers. Planted early re-emission gives FAIL two-emitters; all acked IDs survive, no duplicates (checker). Merged with --no-ff, e2e green.
<!-- SECTION:FINAL_SUMMARY:END -->
