---
id: TASK-0156
title: 'Hold tail under loss: 200 ms retransmit floor on the replication stream'
status: To Do
assignee: []
created_date: '2026-12-14T23:27:28Z'
updated_date: '2026-12-14T23:47:31Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0148: both ends of the replication TCP socket now set TCP_RTO_MIN_US 10 ms, TCP_RTO_MAX_MS 1000 (the kernel's minimum) and TCP_THIN_LINEAR_TIMEOUTS (crates/bennu-rig/src/tcpopt.rs tune_replication; supervisor connect_receiver and receiver accept). Not set: TCP_QUICKACK, TCP_USER_TIMEOUT (owner: a stall must not end the connection/role), route rto_min. Note the variance from the handshake starts at the old 200 ms floor and decays over the first few dozen round trips. Measured in 0148 (eval/comparison.md 'Replication stall'): flap hold p99 0.47-1.29 s -> 54 ms, outage-20 52-92 -> 17-22 ms; loss-5 and loss-1 tails see that section. Every queue.log sample carries the socket's TCP_INFO (rto, backoff, retransmits), handy for this task.
<!-- SECTION:NOTES:END -->
