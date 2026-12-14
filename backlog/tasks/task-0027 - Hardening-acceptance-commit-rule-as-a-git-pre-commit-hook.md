---
id: TASK-0027
title: 'Hardening: acceptance-commit rule as a git pre-commit hook'
status: To Do
assignee: []
created_date: '2026-12-13T01:03:36Z'
updated_date: '2026-12-14T22:20:44Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
priority: low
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
merged from TASK-0033 (TASK-0051 triage): edits to acceptance/ and other paths left unstaged and committed with git commit -a are caught only by the HEAD check at the next lint; the hook covers it.

TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority low. Mixed acceptance/ commits are already caught after the fact (HEAD and merge-range checks, decision 11); the hook only catches them earlier. Matters only if wave 3 runs many parallel implementers committing acceptance/ changes.
<!-- SECTION:NOTES:END -->
