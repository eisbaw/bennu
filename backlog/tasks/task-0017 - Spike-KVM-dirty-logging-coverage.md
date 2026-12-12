---
id: TASK-0017
title: 'Spike: KVM dirty logging coverage'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:45Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0007
ordinal: 17000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD pitfall 'KVM dirty logging misses some writers'. Hypothesis: with vhost off and our device set, KVM dirty logging plus QEMU's own dirty tracking marks every guest RAM page changed by CPU stores and virtio-blk/virtio-net DMA. Test: copy only pages reported dirty between two cuts and compare with a full capture using the oracle.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Falsification criterion recorded in hyp before testing
- [ ] #2 Workloads include CPU-only writes, virtio-blk reads into guest RAM and network receive
- [ ] #3 Any missed page is reported with the writer responsible, or the hypothesis is assessed supported with linked evidence
<!-- AC:END -->
