---
id: TASK-0058
title: 'Device-state compare: CMOS RAM byte-wise except the clock registers'
status: Done
assignee: []
created_date: '2026-12-13T14:25:23Z'
updated_date: '2026-12-13T17:53:55Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
ordinal: 58000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0047 ignore-lists mc146818rtc (14)/cmos_data as one field because rtc_pre_save recomputes the clock registers at save; that hides the other CMOS bytes too (acceptance/BLINDSPOTS.md). Compare cmos_data byte by byte and ignore only the clock register offsets (0x00-0x09 and century), with a fixture per ignored byte range.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A changed non-clock CMOS byte is named by the device-state compare; the clock bytes are still ignored with a fixture
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0059. Both widen the device-state compare oracle; one task.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0059: Both widen the device-state compare oracle; one task.
<!-- SECTION:FINAL_SUMMARY:END -->
