---
id: TASK-0047
title: Device-state equality after load on the standby
status: To Do
assignee: []
created_date: '2026-12-13T12:34:58Z'
updated_date: '2026-12-13T12:39:01Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 47000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD gap 3 and the TESTING.md full-state oracle. Device state is checked only in transport today. migrate-incoming works once per process, so compare at promotion (before cont, save the standby's device state and compare it with the primary's at that cut), and at more cuts by loading the kept copy into a scratch, stopped QEMU. Absorbs TASK-0007 AC3; TASK-0007 AC5 (blind spots) is absorbed too.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 At promotion in each journey run, the re-saved standby device state equals the primary's at that cut, modulo an ignore-list in acceptance/; each entry names one field and has a fixture showing it differs without the entry; no section wildcards. The compare prints how many sections and fields it compared, which must be >0 and include cpu and kvmclock
- [ ] #2 Plant (in e2e): one named field is changed before delta::seal (CRC valid); the report names exactly <section>/<field>, not a CRC error
- [ ] #3 Blind spots (state no capture path sees) are listed in acceptance/ (closes TASK-0007 AC5)
<!-- AC:END -->
