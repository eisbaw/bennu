---
id: TASK-0162
title: Plants compiled out of the shipping fork build
status: To Do
assignee: []
created_date: '2026-12-15T06:45:26Z'
updated_date: '2026-12-15T22:31:42Z'
labels:
  - safety
  - mvp
dependencies: []
priority: high
ordinal: 159000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. x-plant-passthrough, plant-ahead and the global virtio_plant_drop_vq in virtio core ship in the fork; any QMP client can open the gate. Compile them behind a build flag used only by the rig's test build.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Release build has no plant QMP commands or properties (checked by a test); rig build keeps them and the plant journeys still bite
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
COMPASS review 2026-12-16 (549de2d). MVP safety item: any QMP client can open the gate. Do together with TASK-0139 (release build).
<!-- SECTION:NOTES:END -->
