---
id: TASK-0025
title: 'Hardening: trim and tidy the QEMU builds'
status: Done
assignee: []
created_date: '2026-12-13T00:34:41Z'
updated_date: '2026-12-13T17:53:49Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 25000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0003. (1) nix build .#qemu runs make all: about 2700 ninja targets (unit tests, tools, fp tests) versus 1718 for just qemu-build's qemu-system-x86_64 target; it took 9-22 min on the loaded dev host. Build only what is installed/needed, keeping the configure flags shared. (2) just qemu-build copies the pinned subprojects over qemu/subprojects/ when the set changes but never removes files from an older revision. (3) Every qemu-build reruns the always-stale qemu-version.h generator (harmless, no recompiles); confirm nothing else is rebuilt on a no-op.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 nix build .#qemu builds only the targets it installs, measured before/after
- [ ] #2 A wrap revision bump leaves no stale files in qemu/subprojects
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0026. Same surface (QEMU build); its three points are carried there.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0026: Same surface (QEMU build); its three points are carried there.
<!-- SECTION:FINAL_SUMMARY:END -->
