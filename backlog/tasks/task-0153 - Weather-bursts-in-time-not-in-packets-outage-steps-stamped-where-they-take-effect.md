---
id: TASK-0153
title: >-
  Weather: bursts in time, not in packets; outage steps stamped where they take
  effect
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-14T23:27:22Z'
updated_date: '2026-12-15T00:22:47Z'
labels:
  - wave-5
  - eval
dependencies: []
priority: high
ordinal: 150000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-15 (code read of weather.rs case("burst"), Rig::weather and fence.rs apply_weather; nothing run). (1) weather-burst is 'loss gemodel 1% 30% 100% 0%' on two separate netem instances (heartbeat band 1:1 and data band 1:2). netem advances the Gilbert-Elliott chain once per packet, not per unit of time. The heartbeat band carries about 100 packets/s, so 'a burst of 3.3 packets' there is a 33 ms blackout of heartbeats and probe roughly once a second, and 0.7^4 of them pass 50 ms: that is an outage-50 once every few seconds, which is what the 6 of 8 needless failovers show (eval/comparison.md gives the same arithmetic). On a stalled TCP stream the only packets are retransmissions, one per RTO, so the bad state (30 % chance to leave per packet) persists across exponentially growing timeouts: P(k more losses) = 0.7^k, which would give the multi-second stalls of the other 2 of 8 without any property of a real link. A real burst is bounded in time (microseconds to a few ms of consecutive packets at 1 Gbit) and hits both bands at once. So TASK-0148's two failure modes are, as far as the code shows, mostly the model. Hypothesis, not measured; falsified if a time-clocked burst case below still fails over or stalls. What stays true whatever the model: an outage of 50 ms+ fails over (outage-50/80, declared) and nothing watches replication progress. (2) Rig::weather stamps the event after two spawned tc batches (node end, then switch end) and apply_weather sleeps from before the first: a spawned tc cost 13-73 ms on a loaded host (TASK-0073), so outage-20 is 20 ms give or take tens, the 20/50 boundary is not resolved, and fault -> promoted of outage cases is counted from after the cut took effect.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 weather-burst-t: seeded outages of 1-40 ms at random gaps (mean one per 200 ms), both bands and both ends in one step, 8 runs; verdicts against a declared ride-out, beside the gemodel rows in eval/comparison.md, with a sentence on which TASK-0148 failure mode survives
- [ ] #2 Each weather step is one netlink call or one tc batch covering both ends (netlink.rs exists), stamped before and after; outage-20 and outage-50 report their measured length, and the report flags a step whose apply took over 5 ms
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Netem over netlink: persistent rtnetlink sockets opened in the node and switch namespaces (setns from a helper thread), a pure netem-args encoder matching tc; each weather step is one send of all qdisc changes (both bands, both ends), stamped before and after (rig.log weather line carries both). 2. weather-burst-t: seeded schedule of 100% loss outages 1-40 ms with exponential gaps (mean 200 ms), both bands and ends, declared ride-out. 3. weather-report: measured outage length and apply time, flag >5 ms. 4. Runs: burst-t x8, burst x8 (gemodel, re-run), outage-20/50 x3. 5. eval/comparison.md and the answer on TASK-0148/0150 burst failures.
<!-- SECTION:PLAN:END -->
