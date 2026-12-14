---
id: TASK-0156
title: 'Hold tail under loss: 200 ms retransmit floor on the replication stream'
status: To Do
assignee: []
created_date: '2026-12-14T23:27:28Z'
labels:
  - perf
  - wave-5
dependencies: []
priority: medium
ordinal: 153000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Weather matrix (TASK-0128): hold p50 is unchanged up to 5 % loss but p99 is 219 ms at 1 %, 225-790 ms at 5 %, 0.7-1.3 s under flapping: a lost tail segment of a batch (or its ack) waits for the kernel's 200 ms minimum retransmission timeout, then backs off. connect_receiver sets TCP_NODELAY and nothing else; the receiver's accepted socket sets nothing. These tails sit right against the --unprotected-after 1000 default (TASK-0136): flapping would drop protection on a link that is up 70 % of the time. Candidates, cheapest first, none tried: 'ip route ... rto_min 5ms' on the replication route (rig topology and the deployment's config, no code in the hot path); TCP_QUICKACK on both ends; TCP_USER_TIMEOUT so a dead stream errors in a bound instead of backing off for minutes; an application-level resend is out of scope. If TASK-0148's stall fix already sets one of these, measure here and close. Rig limit: veth recovers faster than a real link, so the lab (TASK-0140) repeats one cell.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 weather-loss-1, weather-loss-5 and weather-flap, 3 runs each, before and after on the same host load: hold p99 under 30 ms at 1 % loss and under 150 ms under flapping, or the floor named with numbers; table in eval/comparison.md
<!-- AC:END -->
