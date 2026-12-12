---
id: TASK-0020
title: Measure sync bandwidth across checkpoint cut policies
status: To Do
assignee: []
created_date: '2026-12-12T22:53:16Z'
updated_date: '2026-12-12T23:31:12Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0022
ordinal: 20000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PoC-D. On PoC-C, measure replication bandwidth (bytes/s and bytes per committed checkpoint), checkpoints/s, primary pause and packet hold time under cut policies: (a) periodic; (b) when it makes sense (previous batch ACKed, or dirty volume over a threshold, with minimum gap); (c) on guest idle; (d) on external observation: the gate triggers a cut when output is pending; no output means no commit needed. Every output path must go through the gate for (d) to be correct. Workloads: idle, transactions, RAM-heavy writer. Thresholds and expectations recorded in hyp before measuring.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Each policy implemented as a PoC cut policy and passes the acceptance checker on the local rig
- [ ] #2 Bandwidth, bytes per checkpoint, checkpoints per second and packet hold time measured per policy and workload; raw data committed
- [ ] #3 hyp assessment compares policies with linked evidence and states which to pursue and why
<!-- AC:END -->
