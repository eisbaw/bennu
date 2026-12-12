---
id: TASK-0010
title: 'Spike: COLO with a paused secondary as our checkpoint path'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:28Z'
updated_date: '2026-12-12T22:42:08Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0002
  - TASK-0003
  - TASK-0004
  - TASK-0009
ordinal: 10000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Milestone 0a, closes PRD open decision 1. Hypothesis (in hyp, with falsification criterion and numeric bounds committed before the first evidence): COLO's checkpoint loop, filter-buffer and the replication driver can drive a secondary that never runs vCPUs until promotion, with a patch series below a stated diffstat bound. Local machine, flake QEMU. Timebox: 3 days; if exceeded, assess with what exists and stop.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 hyp hypothesis, criterion and bounds committed before any evidence commit; assessed with linked evidence at the end
- [ ] #2 Evidence that the secondary never ran vCPUs before promotion
- [ ] #3 Output hold shown by client-side capture timestamps against checkpoint ACK, not QEMU logs
- [ ] #4 Patch diffstat recorded as evidence; PRD open decision 1 updated with outcome and reason
<!-- AC:END -->
