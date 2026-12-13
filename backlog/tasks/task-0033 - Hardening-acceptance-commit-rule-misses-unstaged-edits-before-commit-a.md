---
id: TASK-0033
title: 'Hardening: acceptance-commit rule misses unstaged edits before commit -a'
status: To Do
assignee: []
created_date: '2026-12-13T04:00:47Z'
updated_date: '2026-12-13T08:14:47Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 33000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred from the TASK-0006 deep gate. 'just lint' checks HEAD and the index; edits to acceptance/ and other paths left unstaged and then committed with 'git commit -a' are only caught by the HEAD check at the next lint. Related: TASK-0027 (pre-commit hook / range check).
<!-- SECTION:DESCRIPTION:END -->
