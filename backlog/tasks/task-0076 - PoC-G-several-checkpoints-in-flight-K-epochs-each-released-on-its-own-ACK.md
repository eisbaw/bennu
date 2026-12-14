---
id: TASK-0076
title: 'PoC-G: several checkpoints in flight (K epochs), each released on its own ACK'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T20:09:08Z'
updated_date: '2026-12-14T03:14:19Z'
labels:
  - poc
  - wave-5
  - parked
dependencies: []
ordinal: 76000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Generalization dial 1. Today K = 1: no new cut is shipped and released while the previous epoch is unACKed. With K > 1, epochs E, E+1, ... E+K-1 are shipped back to back, the standby stages each separately and applies them strictly in order, and the gate releases epoch E on ACK E. This helps long or slow links (WAN, ~1 GbE, the lab), where one round trip plus a large batch dominates the hold. filter-remus already tags packets with epochs, so it fits. Invariants: apply strictly in parent order; ACK E only after E and all its parents are applied; a failover activates the newest whole epoch. Interacts with TASK-0075 (streaming) and the standby's staging memory.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 K is a setting; K = 1 reproduces today's hold and bytes within noise (regression anchor)
- [x] #2 Planted 'ACK E+1 before E is applied' or 'release E+1 on ACK E', with a kill while both are in flight, gives a named FAIL (missing ID or wrong generation), shown red then green
- [x] #3 A sweep of K (1, 2, 4) on a link with added delay (netem, e.g. 0, 5, 20 ms RTT) and the txn and RAM-writer workloads gives hold and throughput per setting; staging memory recorded
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Fable variant: K=2 in flight, squash-on-queue. 1. hyp first. 2. acceptance commit: gate log '<t> inflight <K>' (rule: block E while E-K unreleased), fixtures, journey/gate expected for pocg-inflight (PASS) and pocg-release-next (FAIL missing-id). 3. Supervisor --inflight K: K=1 unchanged code path; K>1 sends without waiting, an ack thread feeds a channel, acks are handled while waiting for the next cut; the cut waits while K are in flight, so later output squashes into the filling epoch (the dirty bitmap and the open epoch are the queue). Plug holds up to K closed epochs. Plant release-next: on ack E also release E+1. Receiver: staged bytes per commit (socket queue); journal replay bound from the K-th ancestor. 4. Journeys: periodic 1 s cuts, 1.2 s one-way delay on the primary's replication egress, so E+1 is in flight at ack E. 5. Sweep K=1,2 on the shaped links. 6. merge --no-ff, e2e, push.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Deferred to wave 5 (Fable review): it helps mainly on delayed links (WAN, lab). Variant to try: K=2 in flight with squash-on-queue.

Landed: acceptance 41b1624 (gate log '<t> inflight <K>', second-block-in-flight means block E while E-K unreleased; fixtures inflight-two PASS, inflight-two-third-block FAIL; journey/gate expected for pocg-*), code 49b14fc, results c3dffec, merge 3a6eedc. Design (Fable variant, K=2 + squash-on-queue): supervisor --inflight K; K=1 runs the old synchronous code untouched. K>1: send without waiting, an ack thread feeds an mpsc channel, the main thread releases on acks while it waits for the cut (1 ms poll) or for a slot; no cut while K in flight, so the filling epoch and its dirty bitmap are the squash queue (no batch merging code). Plug holds up to K closed epochs; QEMU's queue needed no change (bennu_released is a high-water mark). Receiver unchanged in protocol (applies in parent order); logs 'staged' (batch + FIONREAD queued) per commit; --inflight K moves PoC-J's replay bound to the K-th ancestor's ack (over-replay is harmless).
AC1: K=1 on veth (3 seeds) pocj kv hold 9.7-10.9 (earlier 10.5-13.9 on a busier host), txn 9.3-11.0 (9.5-11.0), kv 524 KB/cut (PoC-H fused 534).
AC2: red pocg-release-next: FAIL reply-timeout missing-id <nonce>:8 (ID K), gate oracle FAIL release-before-ack early-frame; green pocg-inflight: PASS, checked in the run 'newest shipped 21, at most 2 in flight, promoted 20'. Both in the selftest. Determinism: periodic 300 ms cuts and a 450 ms one-way netem delay on the primary's repl egress (node side, so the kill's cut drops E+1 still queued there), installed before the supervisor connects (heartbeats share the link; a delay starting mid-stream is a gap the 50 ms detector would see). Rig kill latency 4-8 ms vs a 300 ms window.
AC3: narrowed by the owner to K=1,2 on the shaped links: 1g and 1g5 txn/kv, 1g20 kv, 3 seeds; no K=4, no writer K=2. No cut overlapped in any K=2 run: one synchronous client never has output while a batch is in flight. Hold equal or slightly worse; staging same order (kv 1g5 810-944 KB vs 792-1999). K=2 dominated on these workloads (hyp H-4ec8580d supported 0.85). sup CPU for K>1 stops at the send (not comparable).
Filed: TASK-0102 (workload with overlap), TASK-0103 (pipelined-path gaps), TASK-0104 (heartbeat FIFO, unshaped journal), hardening,wave-4,parked.
Gotchas: perl s||| with '||' in the pattern matches empty at offset 0 (used Edit instead). netem default limit 1000 packets would drop a burst. A 1.2 s RTT would make the 22 MB seed slow; 450 ms is fine.

Correction: the journeys now use 1 s periodic cuts, a 1.2 s one-way delay and kill on ack 6 (commit 7ae9005), as journey.expected describes. At 300/450 ms an e2e at load 116 cut the link 460 ms after the client's ack and E+1 was committed: plant void, caught by the run's own precondition. The planted window is one cut period. 4/4 as expected at load 90-113. Merged 27fba23 (the first merge 3a6eedc was unpushed and replaced); nix develop -c just e2e exit 0, 262 tests, selftest 63 checks, 31 replays reproduced, rig run 590 s of the 600 s budget at load ~100 (TASK-0105). Pushed master.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-G built: --inflight K (shipping path), acks handled by a reader thread, releases in order, no cut while K are in flight (squash-on-queue via the filling epoch). The gate log declares inflight K. K=1 reproduces today's rows. Planted release of E+1 on the ack of E gives FAIL missing-id (pocg-release-next), and pocg-inflight PASSes with two in flight at the kill. Swept K=1,2 on 1 Gbit RTT 0/5/20 ms: no cut overlapped with one synchronous client, so K=2 is dominated on these workloads (TASK-0102 for a workload with overlap).
<!-- SECTION:FINAL_SUMMARY:END -->
