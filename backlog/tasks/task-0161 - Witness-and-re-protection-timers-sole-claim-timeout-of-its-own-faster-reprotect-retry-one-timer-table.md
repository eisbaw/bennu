---
id: TASK-0161
title: >-
  Witness and re-protection timers: sole-claim timeout of its own, faster
  reprotect retry, one timer table
status: To Do
assignee: []
created_date: '2026-12-15T06:45:20Z'
labels:
  - availability
dependencies: []
priority: medium
ordinal: 158000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. FENCE_TIMEOUT (2 s) doubles as the sole claim's connect timeout (explains ~5 s cut -> sole in witness-return). The reprotect retry is 1 s (about 0.4 s avg lost). Timers (50 ms standby timeout that must equal witness::HOLDER_TIMEOUT, 10 ms probe, 200 ms silent bound, 1 s unprotected-after, 1 s retry, 250 ms lease poll) sit in four files coupled by value. Put them in one table; sole-claim timeout 200-500 ms; retry 100-200 ms.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 One timer table; witness-return cut -> sole and reprotect-cycles kill -> re-protected before/after
<!-- AC:END -->
