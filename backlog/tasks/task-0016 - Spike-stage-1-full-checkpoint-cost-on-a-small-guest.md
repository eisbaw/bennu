---
id: TASK-0016
title: 'Spike: stage-1 full checkpoint cost on a small guest'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:45Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0003
  - TASK-0004
  - TASK-0007
ordinal: 16000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Is PRD stage 1 (full checkpoint each cut) viable as the first protocol? Using existing QEMU mechanisms, repeatedly capture a running small guest and restore in a second QEMU; measure pause time and bytes per checkpoint. Record hypothesis and expected ranges in hyp first.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Pause time and checkpoint size measured over many repetitions for at least two guest RAM sizes; raw data committed
- [ ] #2 Restored state checked with the full-state oracle, not only by booting
- [ ] #3 hyp assessment states whether stage 1 meets a usable checkpoint rate for the reference workload
<!-- AC:END -->
