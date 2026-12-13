---
id: TASK-0046
title: Dirty bits survive a failed cut; stock migrate refused while tracking
status: To Do
assignee: []
created_date: '2026-12-13T12:34:57Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 46000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD gap 2. A cut that fails after the bitmap is cleared loses dirty pages, and a stock migrate on the same QEMU turns tracking off without warning. On failure, re-mark the copied pages (or fall back to a full resync) and refuse migrate while tracking is on.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Planted cut failure after the bitmap is cleared, then the next cut: the debug cross-check reports zero missed pages and the journey passes
- [ ] #2 Without the fix, the same plant is caught by the cross-check naming a guest address (shown red first)
- [ ] #3 A stock migrate on a tracking QEMU is refused with a named error
<!-- AC:END -->
