---
id: TASK-0054
title: Output policy becomes the supervisor default
status: To Do
assignee: []
created_date: '2026-12-13T12:39:26Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 54000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD Decision 8. This changes expected verdicts, so it follows Decision 11: an acceptance/-only commit, then the code, then a --no-ff merge. Plants that need N cuts or exact triggers (clear-dirty-bit, drop-page with --epochs, early-release) can quietly stall or hit a trigger mismatch under the output policy, so scenarios that depend on a policy pin it explicitly.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Existing journeys keep their verdicts and their plant evidence (planted-clear, dropped-page, stalled-epoch, armed); policy-dependent scenarios pin their policy; the journey.expected and gate.expected comments are updated in an acceptance/-only commit
<!-- AC:END -->
