---
id: TASK-0058
title: 'Device-state compare: CMOS RAM byte-wise except the clock registers'
status: To Do
assignee: []
created_date: '2026-12-13T14:25:23Z'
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
