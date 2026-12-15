---
id: TASK-0165
title: Witness answers lease reads concurrently; claims get a short read timeout
status: To Do
assignee: []
created_date: '2026-12-15T19:46:27Z'
labels:
  - availability
dependencies: []
priority: medium
ordinal: 162000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. The witness accept loop is serial with a 1 s read timeout: one silent connection delays the next claim by up to 1 s against a 50 ms detection budget, and lease polls queue behind a 2 s fence wait.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A silent client connection held open during a failover does not delay kill -> promoted beyond a stated bound (journey, ~3 runs)
<!-- AC:END -->
