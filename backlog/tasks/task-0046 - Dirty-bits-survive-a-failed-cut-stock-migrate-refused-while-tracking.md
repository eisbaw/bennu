---
id: TASK-0046
title: Dirty bits survive a failed cut; stock migrate refused while tracking
status: To Do
assignee: []
created_date: '2026-12-13T12:34:57Z'
updated_date: '2026-12-13T12:39:00Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 46000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD gap 2. A cut that fails after the bitmap is cleared loses dirty pages, and a stock migrate on the same QEMU turns tracking off without warning. Fix: re-mark the copied pages' dirty bits on failure (one approach, not a full resync), recover instead of ending the run, and refuse migrate while tracking is on. Trap: supervisor.rs advances the cross-check shadow (delta::sync_changed) alongside x-remus-cut whether or not the cut succeeds, so the cross-check is blind to this bug until the shadow advances only on a sealed batch. Use a quiet victim page, because later batches repair tears.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Planted fail-after-clear (a test-only fault knob in x-remus-cut, confirmed by a planted-fail <E> log line); the guest writes a marker to one victim page only in epoch E. The shadow advances only on a sealed batch; at the next cut the cross-check reports zero missed pages and the standby RAM equals the reference copy
- [ ] #2 Without the fix, the cross-check prints missed-page <victim gpa> and the oracle names the same GPA (red first)
- [ ] #3 gate-check passes on the failed-cut run (E is not released before an ack of a batch covering it) and the stall watchdog stays quiet
- [ ] #4 A stock migrate is refused with a named error, and a page written after the refusal is in the next batch (tracking still on); without the refusal, a migrate followed by a cut is caught by the cross-check naming a missed address
<!-- AC:END -->
