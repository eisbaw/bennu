---
id: TASK-0148
title: 'Burst loss on the replication link: needless failovers and replication stalls'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:30:39Z'
updated_date: '2026-12-15T22:31:39Z'
labels:
  - wave-5
  - detection
dependencies: []
priority: high
ordinal: 146000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by the weather matrix (TASK-0128, weather-burst: netem loss gemodel 1% 30% 100% 0%, mean burst 3.3 packets, on both bands of primary-repl). 8 runs, declared ride-out, 0 rode it out. (a) 6 of 8 failed over a live primary 1.5-8.6 s in: a burst of 5+ heartbeats gives the 50 ms gap and the one 10 ms ICMP probe crosses the same link and band, so it is lost in the same burst; the witness fences and grants. Safe in every run (fence before RARP, no missing-id, no two-emitters) but needless. (b) 2 of 8 the replication TCP stream stalled for seconds (retransmission backoff, hyp H-d7cfb9fa) while heartbeats and probes got through: claims refused on answered probes, primary output held, client timed out with nobody taking over (an outage until a later detection at +19 s, or none). hyp H-7675c370 (supported), H-d7cfb9fa. Candidate fixes: probe over a second path (witness link or client segment) so one link's burst cannot both start and confirm a claim; several probes spread over the timeout, or a timeout longer than the longest burst to ride out (the trade against kill -> promoted, about 50 ms per 50 ms of timeout); for (b), detect replication progress (oldest unacked batch age on the primary, reported in heartbeats) and treat a stalled stream as a failure, or a replication transport with a bounded retransmit (no RTO backoff into seconds).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 weather-burst rides out (kept PASS) in 3 of 3 runs, or the declared expectation changes with a PRD decision saying why
- [x] #2 Kill -> promoted on a clear link stays within 20 ms of today's (66-123 ms)
- [x] #3 A replication stall with heartbeats alive is fixed at its root without a role change (AC replaced: the former 'ends in a fenced failover' is superseded by TASK-0136, where a stall leads to unprotected with the witness's grant): the replication socket's retransmission wait is bounded, shown by TCP_INFO in queue.log and weather-burst-data before/after
- [x] #4 The held-egress waterlevel (held bytes and frames, tail drops, oldest held frame age, unacked batch age, catch-up batch) is recorded in every queue-gated run and reported for the burst and outage weather cases before and after
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Scope per owner: failure mode 2 only, no role change on a stall. 1. weather case burst-data (burst loss on the replication data band only; heartbeats and probe clear) isolates the stall. 2. Waterlevel: supervisor samples x-bennu-queue every 20 ms on its own monitor (queue.log), plus the oldest unacked batch age; weather-report adds max held KB/frames, max oldest held frame age, drops, catch-up batch. 3. Measure before (burst-data, burst x8, outages, flap, loss-5, clear). 4. Root-cause fix on the replication sockets (RTO min/max), measure after.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Scope narrowed 2026-12-15 (owner design): in this task fix only failure mode 2 (the 10 s replication stall while heartbeats get through) and record the held-queue waterlevel. Failure mode 1 (needless failover when a burst eats heartbeats and probe) moves to the witness-arbiter task, which decides from all three links instead of a second-path probe.

Root cause of mode 2 (hyp H-d7cfb9fa, evidence E-71362be4): the replication socket's RTO, 200 ms floor doubling to 12.9 s over 6 lost retransmissions of one segment (TCP_INFO in queue.log); the per-packet gemodel keeps the data band bad across the backoff since retransmissions are its only packets (TASK-0153). Fix (tcpopt.rs tune_replication, both ends): TCP_RTO_MIN_US 50 ms, TCP_RTO_MAX_MS 1000 (kernel minimum), TCP_THIN_LINEAR_TIMEOUTS; no USER_TIMEOUT (no role change). 10 ms floor tried: burst-data 8/8 ride-out, flap p99 54 ms, but clear link spurious retransmissions (4-8/run) and p99 36-44 ms in 2/3; 50 ms kept: clear p99 6.5-11, flap 170 (was 466-1290), burst-data 6/8 (was 5/8; 2 FAILs were 11-15 lost retransmissions at the 1 s cap: the model, not tunable below 1 s). After repeated stalls the RTO estimate itself sits at 1000 ms. New: weather-burst-data case (data band only), queue.log sampler on a 5th QMP monitor (queue.sock) every 20 ms with unacked-ms and TCP_INFO, weather-report waterlevel table. Tail drop never hit (queue peaked 0.1-5 KB, synchronous txn client). AC#1 (weather-burst 3/3 ride-out) NOT met: mode 1 is TASK-0150 by owner scope (2/8 needless failovers at the 10 ms floor, 4/8 before). AC#2 kill->promoted: interleaved same-load runs 66.8-76.1 vs 72.9 (10 ms) and 73.4-98.6 vs 80.7-438.8 (50 ms, load ~100). Unplanned outage-50 r1 (before batch) rode out a 42 ms logged outage: TASK-0153's step timing.

COMPASS review 2026-12-16 (549de2d). Closed: AC1 (burst ride-out) superseded by TASK-0150 (burst-t 8/8 ride out) and TASK-0136; the stall is fixed at its root.
<!-- SECTION:NOTES:END -->
