---
id: TASK-0148
title: 'Burst loss on the replication link: needless failovers and replication stalls'
status: To Do
assignee: []
created_date: '2026-12-14T22:30:39Z'
updated_date: '2026-12-14T23:03:14Z'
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
- [ ] #2 A replication stall with heartbeats alive is detected and ends in a fenced failover within a stated bound, shown by a weather case
- [ ] #3 Kill -> promoted on a clear link stays within 20 ms of today's (66-123 ms)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Scope narrowed 2026-12-15 (owner design): in this task fix only failure mode 2 (the 10 s replication stall while heartbeats get through) and record the held-queue waterlevel. Failure mode 1 (needless failover when a burst eats heartbeats and probe) moves to the witness-arbiter task, which decides from all three links instead of a second-path probe.
<!-- SECTION:NOTES:END -->
