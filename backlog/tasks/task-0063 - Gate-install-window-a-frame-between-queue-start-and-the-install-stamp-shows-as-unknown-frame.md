---
id: TASK-0063
title: >-
  Gate install window: a frame between queue start and the install stamp shows
  as unknown-frame
status: To Do
assignee: []
created_date: '2026-12-13T16:09:15Z'
updated_date: '2026-12-14T22:20:50Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
priority: low
ordinal: 63000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The rig stamps the gate's install after object-add of filter-remus returns (TASK-0050), as it did after tc qdisc add for sch_plug. A guest frame emitted inside that QMP round trip is held by the queue but ignored at the emitter (stamped before install), so its switch frame pairs with nothing: unknown-frame. Rare with a quiet guest at install; documented in FORMATS.md gate gaps. Fix: take the install stamp from QEMU (the filter's start) or ignore switch frames that pair with a pre-install emission.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A planted frame inside the window gives PASS, and a real unknown frame still FAILs
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority medium: a guest frame inside the filter-remus install round trip gives a false unknown-frame FAIL. Wave-3 runs with a chattier guest or a busier lab network make the flake likelier and cost a rerun each time.
<!-- SECTION:NOTES:END -->
