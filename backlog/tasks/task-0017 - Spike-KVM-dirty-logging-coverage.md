---
id: TASK-0017
title: 'Spike: KVM dirty logging coverage'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:45Z'
updated_date: '2026-12-12T22:42:09Z'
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
PRD pitfall 'KVM dirty logging misses some writers'. Hypothesis: with vhost off and our device set, the dirty set QEMU obtains (state which: dirty bitmap, dirty ring, or both; and how it is read on unpatched QEMU, e.g. pre-copy migration) covers every guest RAM page changed by CPU stores, virtio-blk reads into RAM and network receive. Method: copy only pages reported dirty between two cuts and compare against an independent capture. Timebox: 2 days.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Positive control first: deliberately dropping one reported-dirty page is flagged by the oracle
- [ ] #2 Falsification criterion and KVM dirty-tracking mode committed in hyp before testing
- [ ] #3 Each missed page is reported with the responsible writer, or the hypothesis is assessed supported, scoped to the writers exercised
<!-- AC:END -->
