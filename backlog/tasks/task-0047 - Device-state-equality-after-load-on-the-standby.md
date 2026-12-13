---
id: TASK-0047
title: Device-state equality after load on the standby
status: To Do
assignee: []
created_date: '2026-12-13T12:34:58Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 47000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD gap 3 and TESTING.md full-state oracle. Today device state is checked only in transport. After promotion's load, and before cont, save the standby's device state and compare it field by field with the primary's at the same cut. Any ignore-list entry (e.g. kvmclock) lives in acceptance/ with its reason (absorbs TASK-0007 AC3).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Primary and loaded-standby device state compare equal modulo a documented ignore-list, over a few cuts
- [ ] #2 A planted changed device field (not on the list) is reported by section and field name
<!-- AC:END -->
