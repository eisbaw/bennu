---
id: TASK-0145
title: 'Pause: drop the unused AHCI controller and vmport from the machine'
status: To Do
assignee: []
created_date: '2026-12-14T22:19:49Z'
labels:
  - perf
  - fable-review
dependencies: []
priority: low
ordinal: 143000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
After TASK-0082 the device save is 0.8-1.3 ms of a 2.7-7 ms pause, and per section (one traced run, eval/comparison.md) the largest are now ich9_ahci 0.14 ms, ICH9LPC 0.07, vmmouse 0.06, cpu 0.04: devices a diskless guest never uses. q35 takes sata=off and vmport=off as machine properties (a guess that both exist on pc-q35-11.1 and that the guest kernel boots without them: check first). About 0.2 ms per cut if it holds, and a smaller device state. Changes the device set, so the device-state expectations in acceptance/ move in their own commit. Skip if the storage decision keeps AHCI.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Device save p50 before and after on fused-txn (3 runs), and the per-section list; the journeys and the device compare keep their verdicts
<!-- AC:END -->
