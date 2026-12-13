---
id: TASK-0017
title: 'Spike: KVM dirty logging coverage'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:45Z'
updated_date: '2026-12-13T10:23:11Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0002
  - TASK-0007
ordinal: 17000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD pitfall 'KVM dirty logging misses some writers'. PoCs are RAM-only, so the relevant writers are CPU stores and virtio-net receive DMA. Hypothesis: with vhost off, the dirty set QEMU obtains (state which: dirty bitmap, dirty ring, or both; and how it is read on unpatched QEMU, e.g. pre-copy migration) covers every guest RAM page changed by those writers. Method: copy only pages reported dirty between two cuts and compare against an independent capture. Timebox: 2 days.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Positive control first: deliberately dropping one reported-dirty page is flagged by the oracle
- [ ] #2 Falsification criterion and KVM dirty-tracking mode committed in hyp before testing
- [ ] #3 Each missed page is reported with the responsible writer, or the hypothesis is assessed supported, scoped to the writers exercised (CPU stores, virtio-net receive)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0024: the positive control exists: poc-a2-drop-page drops one changed page from a batch and the full-state oracle names its GPA (in just e2e, outcome in acceptance/oracle.expected). Ground truth for dirty-log coverage: delta::sync_changed over the shared RAM file vs a shadow (pages a bitmap missed = pages the compare finds that the bitmap did not mark). Compare only on a cut that resumes (supervisor --epochs N --reference FILE): the last-cut-without-cont variant hid torn cuts because later batches heal them.
<!-- SECTION:NOTES:END -->

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:33Z

---

PoC review: PoC-A2's (TASK-0024) page compare between two cuts is an independent ground truth for this spike: every page whose content changed must be in the dirty set QEMU reports (reported-but-equal is normal). PoC-C (TASK-0022) now depends on this spike for the choice of dirty-tracking mode.

---
<!-- COMMENTS:END -->
