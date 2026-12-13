---
id: TASK-0083
title: >-
  Promotion without vmdesc is untested; QEMU logs 'Expected vmdescription
  section'
status: To Do
assignee: []
created_date: '2026-12-13T21:17:30Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 83000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0080: x-bennu-cut asks for no vmdesc unless the device state is kept for a compare (--keep-dev, --reference) or a plant parses it. Every e2e journey keeps it, so no e2e run promotes from a vmdesc-less stream; such a load logs QEMU's 'Expected vmdescription section, but got 0' and goes on. Add one failover journey without --keep-dev, and decide whether the noise needs silencing (or drop the vmdesc option if the A/B shows no gain).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A journey promotes from a stream without vmdesc and passes
<!-- AC:END -->
