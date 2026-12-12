---
id: TASK-0012
title: 'Spike: measure fencing latency on the lab'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:29Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0011
ordinal: 12000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Milestone 0b, closes PRD open decision 2. Hypothesis: at least one fencing candidate enforces single authority in well under the one-second budget. Measure from 'decide to fence' to 'old primary can no longer emit' as observed by an independent capture, not by the fencing tool's own report.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Falsification criterion and budget recorded in hyp first
- [ ] #2 Latency distribution per candidate measured on real hardware; raw data committed
- [ ] #3 PRD open decision 2 updated with the chosen mechanism or with why the target is unreachable
<!-- AC:END -->
