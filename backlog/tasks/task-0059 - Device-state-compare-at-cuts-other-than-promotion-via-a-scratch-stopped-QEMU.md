---
id: TASK-0059
title: Device-state compare at cuts other than promotion via a scratch stopped QEMU
status: To Do
assignee: []
created_date: '2026-12-13T14:25:24Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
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
