---
id: TASK-0063
title: >-
  Gate install window: a frame between queue start and the install stamp shows
  as unknown-frame
status: To Do
assignee: []
created_date: '2026-12-13T16:09:15Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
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
