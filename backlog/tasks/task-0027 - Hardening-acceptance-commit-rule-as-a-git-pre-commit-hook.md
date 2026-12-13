---
id: TASK-0027
title: 'Hardening: acceptance-commit rule as a git pre-commit hook'
status: To Do
assignee: []
created_date: '2026-12-13T01:03:36Z'
updated_date: '2026-12-13T08:14:45Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 27000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
just acceptance-commit-rule (TASK-0006) checks HEAD and the staged set. HEAD is after the fact (a mixed commit is caught at the next gate run), and the staged check misses 'git commit <paths>', which records paths regardless of the index. A pre-commit hook (installed by a just recipe, run on the index git actually commits) would block the mixed commit itself. Keep the HEAD check as a backstop.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A recipe installs a pre-commit hook that runs the rule on the commit being made
- [ ] #2 A test shows 'git commit <acceptance path> <other path>' is rejected by the hook
<!-- AC:END -->
