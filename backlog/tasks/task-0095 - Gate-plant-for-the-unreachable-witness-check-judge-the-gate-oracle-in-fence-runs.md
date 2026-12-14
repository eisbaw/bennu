---
id: TASK-0095
title: >-
  Gate plant for the unreachable-witness check; judge the gate oracle in fence
  runs
status: To Do
assignee: []
created_date: '2026-12-13T23:53:07Z'
updated_date: '2026-12-14T22:20:54Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 94000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. fence-witness-unreachable's rig check (no grant, no self-promotion, no standby frame) was shown red only by hand (a fail-open claim in the receiver); the checker itself says INVALID no-kill either way. Add an e2e plant if the check matters beyond wave 3. Also: the fence journeys print the gate oracle's verdict as information and do not compare it with gate.expected.
<!-- SECTION:DESCRIPTION:END -->
