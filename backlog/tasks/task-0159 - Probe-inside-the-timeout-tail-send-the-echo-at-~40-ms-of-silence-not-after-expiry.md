---
id: TASK-0159
title: >-
  Probe inside the timeout tail: send the echo at ~40 ms of silence, not after
  expiry
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T06:45:09Z'
updated_date: '2026-12-15T19:22:14Z'
labels:
  - perf
dependencies: []
priority: medium
ordinal: 156000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. probe_first runs after the 50 ms timeout expires and costs its full 10 ms deadline on every true failure. Send the echo at about 40 ms of silence so its answer (or absence) is known at expiry. Est. ~10 ms off failover.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 pocj-isolate fault -> promoted before/after (~3 runs); burst-t and primary-witness-cut rows unchanged
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Detector sends the ICMP probe PROBE_DEADLINE (10 ms) before the timeout expires (window keyed by the last heartbeat/re-arm stamp); at expiry it reads that probe's answer instead of sending and waiting 10 ms. Probe::send/reply split. Measure pocj-isolate fault->promoted, weather-burst-t and partition-primary-witness-cut x3 before/after.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed. The probe is sent PROBE_DEADLINE before the timeout expires; at the expiry its answer is read. pocj-isolate seeds 1-3, master/branch interleaved, load 46-86: last heartbeat -> detected 65.8/66.7/72.2 ms before, 57.8/56.9/59.9 after (~10 ms off, as estimated); fault -> promoted (RARP) 63.5/74.0/83.2 before, 60.8/65.2/73.9 after (noisy at this load). weather-burst-t PASS x3, 0-1 unanswered probe and claim refused per run, no grant (before: same); partition-primary-witness-cut PASS x3, no probe, no grant (before: same). Gate just e2e exit 0 (623 s). Limit: assumes the heartbeat period (10 ms) is well under the 40 ms lead, else a fault after the early probe's answer re-arms the timeout once.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Probe sent 10 ms before the detection timeout expires; ~10 ms off failover; burst-t and witness-cut rows unchanged.
<!-- SECTION:FINAL_SUMMARY:END -->
