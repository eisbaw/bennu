---
id: TASK-0022
title: 'PoC-C: PRD stage-2 cut and receiver in the QEMU fork'
status: To Do
assignee: []
created_date: '2026-12-12T23:31:11Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0021
ordinal: 22000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The PRD design proper. Primary: QMP-triggered cut (park vCPUs, device state to memory, final dirty sync incl. QEMU's bitmap, copy dirty pages into one sealed batch, swap bitmap, resume); sender thread streams the batch; no new cut while one is in flight. Standby: stage batch against named parent, publish whole, ACK after publication, never run vCPUs before promotion. Gate: sch_plug first; our own epoch-tagged netfilter as a follow-up once this works. Cut policy pluggable.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker PASS over repeated seeded runs; planted 'ACK before publication' and 'release before ACK' bugs each yield FAIL with the right reason
- [ ] #2 Primary pause per cut measured and shown to exclude network transfer (compare with PoC-B)
- [ ] #3 Restored standby state matches an independent capture at the same cut (full-state oracle)
<!-- AC:END -->
