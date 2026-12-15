---
id: TASK-0172
title: 'e2e worst case to 480 s or less: a deterministic commit gate'
status: To Do
assignee: []
created_date: '2026-12-15T22:31:43Z'
labels:
  - mvp
  - tooling
dependencies: []
priority: high
ordinal: 168000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
COMPASS review 2026-12-16 (549de2d). just e2e runs 450-620 s against its 600 s selftest timeout under host load, so the gate fails at random and taxes every task. Move journeys whose bite another journey covers into their recipes, or run independent journeys in parallel (namespaces are per scenario); keep one biting check per safety property in e2e. Host load comes mainly from other sessions on this machine.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just e2e wall at most 480 s at host load ~80 (3 runs), with every safety plant class still represented; the moved journeys listed with the recipe that now runs them
<!-- AC:END -->
