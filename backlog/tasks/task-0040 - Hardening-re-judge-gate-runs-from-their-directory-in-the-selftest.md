---
id: TASK-0040
title: 'Hardening: re-judge gate runs from their directory in the selftest'
status: To Do
assignee: []
created_date: '2026-12-13T07:21:16Z'
updated_date: '2026-12-13T08:14:49Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 40000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The selftest's replay step re-judges the journey directories only. The gate scenarios (gate, gate-early-release) write gate.log, frames and gate-verdict; re-run remus-harness gate-check --run on each after the run and require byte-identical output, as for journeys. Found in TASK-0023.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 selftest re-judges both gate run directories and fails on any difference
<!-- AC:END -->
