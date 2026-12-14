---
id: TASK-0128
title: >-
  Network weather on the replication link: loss, jitter, burst loss, outages,
  flaps, asymmetry (netem + link down)
status: To Do
assignee: []
created_date: '2026-12-14T20:41:15Z'
updated_date: '2026-12-14T20:53:53Z'
labels:
  - wave-5
  - eval
dependencies:
  - TASK-0067
ordinal: 126000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner: emulate network scenarios between the two QEMUs on the local rig, incl. pathological ones, before physical machines. The rig already shapes rate and RTT (netem, -1g/-1g5/-1g20, TASK-0101). Generalise to a 'weather' schedule on the primary-repl link (and optionally heartbeat/witness links), applied mid-run: rate ladder (10M, 100M, 1G, 10G), RTT and jitter, random and burst loss (netem loss gemodel), reordering, duplication, asymmetric (one direction only), outages of a given length (link down or 100% loss: shorter than detection, around it, longer), and flapping (repeated short outages). Each case declares its expected outcome in the manifest before running: no promotion and hold grows by X for short outages; a refused or fenced claim around the detection window; promotion with PASS for long ones; never two servers; never a released frame without its ACK. Measure hold p50/p99, cuts and bytes, false-promotion count, time to recover after the link heals. Limit: one kernel and one host CPU pool, so this tests the protocol and timing logic, not NIC or kernel behaviour on separate machines.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A weather schedule in the scenario manifest (a list of {at, link, netem params | down | up}) applied by the rig mid-run; one short-outage case and one loss case in just e2e or a short recipe, the rest in just weather
- [ ] #2 Matrix run (~3 runs per case): rate ladder, jitter, random loss 0.1/1/5%, burst loss, 20/50/80/200/2000 ms outages, flapping, one-way loss; every case's checker verdict matches its declared expectation; table in eval/comparison.md
- [ ] #3 A planted 'release on send instead of ACK' is caught under loss (red then green)
- [ ] #4 Impact table per weather condition (~3 runs each): replication bandwidth (MB/s, bytes/cut), hold p50/p99, guest pause, and failover with the primary killed during the condition (kill -> promoted, kill -> next client reply), against the clear-link baseline
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner 2026-12-15: after the matrix, impose the external network scenarios and measure their impact on bandwidth, failover latency etc.; added as an AC. Scheduled right after TASK-0067 (partition matrix).
<!-- SECTION:NOTES:END -->
