---
id: TASK-0017
title: 'Spike: KVM dirty logging coverage'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:45Z'
updated_date: '2026-12-12T23:43:33Z'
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

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:33Z

---

PoC review: PoC-A2's (TASK-0024) page compare between two cuts is an independent ground truth for this spike: every page whose content changed must be in the dirty set QEMU reports (reported-but-equal is normal). PoC-C (TASK-0022) now depends on this spike for the choice of dirty-tracking mode.

---
<!-- COMMENTS:END -->
