---
id: TASK-0007
title: Full-state comparison oracle
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0003
  - TASK-0004
ordinal: 7000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD oracle 1 / invariant 5. Capture complete machine state from a QEMU (RAM, CPU/device state, logical disk) and compare two captures, reporting the location of every difference. Use existing QEMU mechanisms (migration to file, memory dump) to capture.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Two captures of the same paused VM compare equal
- [ ] #2 A single flipped RAM byte is reported with its guest address; a changed device field is reported by name
- [ ] #3 Planted-difference fixtures run in just test
- [ ] #4 Known blind spots (state the capture cannot see) listed in task notes
<!-- AC:END -->
