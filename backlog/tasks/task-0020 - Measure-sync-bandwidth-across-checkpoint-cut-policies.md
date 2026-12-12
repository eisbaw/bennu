---
id: TASK-0020
title: Measure sync bandwidth across checkpoint cut policies
status: To Do
assignee: []
created_date: '2026-12-12T22:53:16Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0019
ordinal: 20000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Once the PoC(s) exist, measure replication bandwidth (bytes/s and bytes per committed checkpoint) and the cost to replies (packet hold time) under different cut policies: (a) periodic, fixed interval; (b) when it makes sense, e.g. sender free or dirty volume over a threshold; (c) when the guest is idle; (d) only when the guest is about to make an external observation (output pending) - no external output means no client can have seen state, so no commit is needed. Workloads: idle guest, the transaction workload, and a RAM-heavy writer. Thresholds and expectations recorded in hyp before measuring.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Each policy implemented as a PoC cut policy and passes the acceptance checker on the local rig
- [ ] #2 Bandwidth, bytes per checkpoint, checkpoints per second and packet hold time measured per policy and workload; raw data committed
- [ ] #3 hyp assessment compares policies with linked evidence and states which to pursue and why
<!-- AC:END -->
