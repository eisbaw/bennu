---
id: TASK-0130
title: 'qemu-patches/ is a stale backup of the fork: move to cruft/ or regenerate'
status: To Do
assignee: []
created_date: '2026-12-14T21:49:30Z'
labels:
  - tidy
dependencies: []
priority: low
ordinal: 128000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
qemu-patches/ holds a format-patch export from an earlier fork state and no longer matches the bennu branch on qemu-bennu.git. Since the fork is pushed there, the backup is redundant and misleading. Move it to cruft/ (or regenerate from the bennu branch if a patch export is still wanted) and update any references (TASK-0026 notes, PRD).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 qemu-patches/ either matches the bennu branch exactly or is moved to cruft/; no doc points at stale patches
<!-- AC:END -->
