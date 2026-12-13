---
id: TASK-0040
title: 'Hardening: re-judge gate runs from their directory in the selftest'
status: Done
assignee: []
created_date: '2026-12-13T07:21:16Z'
updated_date: '2026-12-13T17:53:51Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0036. Same concern: what the selftest's replay step re-judges (journeys only, selftest.rs JOURNEYS).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0036: Same concern: what the selftest's replay step re-judges (journeys only, selftest.rs JOURNEYS).
<!-- SECTION:FINAL_SUMMARY:END -->
