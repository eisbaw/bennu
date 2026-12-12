---
id: TASK-0010
title: 'Spike: COLO with a paused secondary as our checkpoint path'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:28Z'
updated_date: '2026-12-12T22:35:45Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0003
  - TASK-0004
  - TASK-0009
ordinal: 10000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Milestone 0a, closes PRD open decision 1. Hypothesis (record in hyp with a falsification criterion first): QEMU's COLO checkpoint loop, filter-buffer and replication driver can drive a secondary that never runs until promotion, with changes small enough to keep as a patch series. Try it on the local machine with the flake QEMU.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 hyp hypothesis with falsification criterion recorded before experiments; assessed with linked evidence at the end
- [ ] #2 Evidence covers: checkpoint delivery to a stopped secondary, output held until checkpoint, disk replication, promotion
- [ ] #3 PRD open decision 1 updated with the outcome (reuse, partial reuse, or fresh) and the reason
<!-- AC:END -->
