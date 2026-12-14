---
id: TASK-0061
title: Bound the in-QEMU egress queue by tail drop
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T16:09:11Z'
updated_date: '2026-12-14T16:57:06Z'
labels:
  - poc
  - wave-3
dependencies: []
ordinal: 61000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The filter-remus queue is unbounded. Bound it and backpressure the guest through sent_cb. Trap (net/net.c filter_receive_iov, qemu_send_packet_async_with_flags): a filter that returns 0 means 'pass on or deliver', which is exactly plant_passthrough. So 'keep the packet with sent_cb and return 0' both holds and delivers it, an early release. It needs a small fork change in net.c so a filter can return a distinct 'queued' result that reaches the sender as 0 without delivering. Shares the stalled-standby scenario with TASK-0066 and TASK-0067.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 The bound is one property with a default and its reason (filter-bennu max-held-bytes, 4 MiB)
- [x] #2 With the standby stalled under kv (plus a guest UDP stream), held bytes stay at or below the bound and drops are counted in x-bennu-queue
- [x] #3 Planted unbounded: the run's held-bytes check names the bytes above the bound
- [x] #4 After acks resume, the guest's TCP recovers from dropped segments, time measured
- [x] #5 A dropped frame never leaves: survival checker PASS, gate oracle names only missing-frame (no early-frame) and every missing frame is a counted drop
- [x] #6 PRD 'apply backpressure' wording replaced by the drop decision
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Tail drop in filter-bennu (max-held-bytes, default 4 MiB; counters in x-bennu-queue). Journeys poc-taildrop[-unbounded]: kv + guest UDP stream, receiver SIGSTOPped 2 s, client released once the queue drops; check held <= bound, missing == dropped, >=1 guest TCP segment dropped, recovery timed; checker PASS, gate oracle missing-frame only.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0050: filter_remus_receive_iov returns the size and drops sent_cb; to backpressure, return 0 when over the bound and keep the packet with sent_cb (net/net.c then stops the NIC's tx until qemu_net_queue flush calls it). qemu_netfilter_pass_to_next at release passes sent_cb NULL. The watchdog reads x-remus-queue held-bytes.

forward-carried from TASK-0049: under the default output-bg a background cut also closes epochs while nothing is held; an empty epoch still needs its x-remus-release (one epoch in flight). A bound/backpressure design should not assume every epoch holds frames.

Fable consult 2026-12-14: a cheaper first option is tail drop above a byte bound in filter-bennu (a frame that never leaves cannot violate output commit; guest TCP reads it as congestion). No net.c change, avoids the return-0 trap. Costs: deviates from the PRD's 'apply backpressure' wording (owner decision), UDP/ARP lost outright, recovery after a stall costs an RTO where sent_cb backpressure is lossless. Falsifier: stall the standby under kv; held bytes stay bounded, guest recovers within 1-2 RTOs.

Owner decision 2026-12-14: tail drop above a byte bound, not sent_cb backpressure ('drop packets -- they will be retransmitted'). Owner context: the guest will likely run WireGuard, so from the host every guest frame is UDP; drops are recovered by the inner TCP inside the tunnel. The PRD's 'apply backpressure' wording is superseded for this queue.

Results (eval/comparison.md 'Egress queue bounded by tail drop'): 3 seeds + a 4th: held max 32760 of 32768; missing at switch == filter drops (2087-2288, about 590 of them during the first checkpoint, before the stall); 7 guest TCP segments dropped per run; client's next ack 110 ms, 123 ms, 132 ms and 2047 ms after the resume (RTO backoff), request -> reply 1.8-3.8 s for a 2 s stall. Plant unbounded: 246 KB held, named.
Gotchas: (1) the gate oracle's emitter capture is filter-dump ahead of the queue, so drops are missing-frame by construction: the journeys expect FAIL missing-frame only (early-frame still fails), and the run checks missing == dropped. (2) A byte bound leaves up to one frame of slack: with 1000-byte datagrams the guest's small TCP segments always fit and none was dropped; the journey uses 60-byte datagrams. (3) The heartbeat detector would read a SIGSTOPped receiver's backlog as a gap, so the journeys run without it (rig promotes). (4) Review found a pre-existing silent drop on the release path (net/queue.c nq_maxlen 10000, no sent_cb); comments corrected, follow-up task filed after merging origin. (5) GSO frames are left out of re-emission with only a warning: TASK-0124, not touched here.

Gate: nix develop -c just e2e exit 0, 538 s, 62 checks (run b2). Run b1 on the previous revision failed only poc-c-dev-delta-base with outcome not-refused-3, the known flake (hyp H-0a374009); code changed after it (equality check, comments), hence b2.

Release-path drop follow-up: TASK-0125.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
filter-bennu tail-drops frames above max-held-bytes (default 4 MiB) and counts them in x-bennu-queue; no backpressure (owner decision). Journeys poc-taildrop[-unbounded] (just taildrop): stalled standby under kv + UDP stream keeps held bytes under a 32 KiB bound, frames missing at the switch equal counted drops, guest TCP recovers 110 ms-2.0 s after the resume (RTO backoff); survival checker PASS, gate oracle only missing-frame; the unbounded plant is named. PRD wording changed to the drop decision.
<!-- SECTION:FINAL_SUMMARY:END -->
