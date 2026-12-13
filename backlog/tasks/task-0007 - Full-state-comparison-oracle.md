---
id: TASK-0007
title: Full-state comparison oracle
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-13T08:14:50Z'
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
PRD oracle 1 / invariant 5; TESTING.md 'Oracle independence'. PoCs are RAM-only, so the state is RAM + CPU/device state. Capture RAM through a path independent of QEMU's RAM-save code (host-side read of a file/memfd memory backend, or dump-guest-memory); device state via the migration stream parsed with QEMU's scripts/analyze-migration.py. Compare two captures and report every difference with its location. Ignore-list (kvmclock/TSC and similar) lives in acceptance/ with a reason per entry. Disk comparison is out of scope until disks are back in scope.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Two captures of the same paused VM compare equal
- [ ] #2 A byte flipped in the live guest (gdbstub or guest helper) is reported with its guest address; a changed device field is reported by name
- [ ] #3 Round trip: capture A, restore into a second paused QEMU, capture B; A equals B modulo the documented ignore-list
- [ ] #4 A fixture shows a device-field difference not on the ignore-list still fails
- [ ] #5 Blind spots (state not visible to any capture path) listed in acceptance/
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Scope-down (orchestrator, per COMPASS + owner steer 'core PoCs'): build only what TASK-0024/0017 need: RAM-file byte compare by guest address and device-blob field diff, biting on a flipped byte and a changed field. AC3 (round trip into a second QEMU), AC5 (blind-spot list) and ignore-list exhaustiveness move to TASK-0014; uncheck/ignore them here.
<!-- SECTION:NOTES:END -->
