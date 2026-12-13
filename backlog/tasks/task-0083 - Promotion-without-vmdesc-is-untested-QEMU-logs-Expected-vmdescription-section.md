---
id: TASK-0083
title: >-
  Promotion without vmdesc is untested; QEMU logs 'Expected vmdescription
  section'
status: To Do
assignee: []
created_date: '2026-12-13T21:17:30Z'
updated_date: '2026-12-13T21:53:22Z'
labels:
  - poc
  - wave-4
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
COMPASS: merged with TASK-0084 and TASK-0060's cut-retry window into ONE production-path journey: fused cut, no vmdesc, promotion, plus a planted failed fused cut that is retried. This is TASK-0080's lock-in, not hardening. Done as one cycle; TASK-0084 closed as merged.
<!-- SECTION:NOTES:END -->
