---
id: TASK-0159
title: >-
  Probe inside the timeout tail: send the echo at ~40 ms of silence, not after
  expiry
status: To Do
assignee: []
created_date: '2026-12-15T06:45:09Z'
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
- [ ] #1 pocj-isolate fault -> promoted before/after (~3 runs); burst-t and primary-witness-cut rows unchanged
<!-- AC:END -->
