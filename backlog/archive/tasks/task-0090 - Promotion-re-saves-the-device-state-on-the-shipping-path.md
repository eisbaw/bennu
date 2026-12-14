---
id: TASK-0090
title: Promotion re-saves the device state on the shipping path
status: To Do
assignee: []
created_date: '2026-12-13T22:58:58Z'
updated_date: '2026-12-14T22:21:19Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 89000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0083/0088. promote::load_and_cont always saves the loaded device state back (split-dev-resave-ms, about 7-9 ms on the rig) for the device-state compare, also on the detector's promotion and in poc-c-production, which compare nothing (no vmdesc). Make the resave conditional on a compare being asked for; then kill -> promoted loses those ms.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: archived. Done by TASK-0096: the resave is conditional (receiver::Detect.resave, promote::prepare_resident's resave flag: only where a device-state compare follows).
<!-- SECTION:NOTES:END -->
