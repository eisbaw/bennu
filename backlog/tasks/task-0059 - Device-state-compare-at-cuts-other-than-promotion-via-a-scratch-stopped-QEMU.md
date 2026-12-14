---
id: TASK-0059
title: Device-state compare at cuts other than promotion via a scratch stopped QEMU
status: To Do
assignee: []
created_date: '2026-12-13T14:25:24Z'
updated_date: '2026-12-14T22:20:49Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
priority: low
ordinal: 59000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0047 compares device state only at promotion (migrate-incoming is once per process). To compare more cuts, load a kept device state into a scratch, stopped QEMU (-incoming defer, its own copy of the RAM file, since a load writes the kvmclock page) and re-save it, as at promotion. Needs the fork's kvmclock fix (loaded clock kept until the VM runs).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 An oracle run compares device state at N cuts, each equal modulo acceptance/devstate.ignore; the dev-field plant is named at a non-final cut
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
merged from TASK-0058 (TASK-0051 triage): compare cmos_data byte by byte and ignore only the clock offsets (0x00-0x09, century) instead of ignore-listing all of mc146818rtc/cmos_data (acceptance/BLINDSPOTS.md), with a fixture per ignored range; AC: a changed non-clock CMOS byte is named.

TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority medium (absorbs TASK-0058): today device state is checked only at promotion; a device-state bug at an earlier cut would show only if the kill lands after it. Worth having before lab runs where failures are expensive to reproduce.
<!-- SECTION:NOTES:END -->
