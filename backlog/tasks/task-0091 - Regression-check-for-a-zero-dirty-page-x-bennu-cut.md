---
id: TASK-0091
title: Regression check for a zero-dirty-page x-bennu-cut
status: To Do
assignee: []
created_date: '2026-12-13T22:58:59Z'
updated_date: '2026-12-14T22:20:54Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 90000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0083: x-bennu-cut failed with EIO when no page was dirty (writev of the empty index returned 0); fixed in the fork (bennu branch, 'a cut with no dirty page writes an empty index'). Found only through a mutant (no re-marking after a failed cut). No test forces a zero-page cut on its own; a quiet guest always dirties something. A cheap check: two unfused cuts back to back with the VM stopped, the second must succeed with pages 0.
<!-- SECTION:DESCRIPTION:END -->
