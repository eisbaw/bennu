---
id: TASK-0017
title: 'Spike: KVM dirty logging coverage'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:45Z'
updated_date: '2026-12-13T11:16:59Z'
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
- [x] #1 Positive control first: deliberately dropping one reported-dirty page is flagged by the oracle
- [x] #2 Falsification criterion and KVM dirty-tracking mode committed in hyp before testing
- [x] #3 Each missed page is reported with the responsible writer, or the hypothesis is assessed supported, scoped to the writers exercised (CPU stores, virtio-net receive)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Done as PoC-C's built-in cross-check (TASK-0022). Mode: KVM dirty bitmap (KVM_GET_DIRTY_LOG, manual-protect KVM_CLEAR_DIRTY_LOG as QEMU uses it) read through QEMU's DIRTY_MEMORY_MIGRATION bitmap (memory_global_dirty_log_sync, then physical_memory_snapshot_and_clear_dirty), which also holds QEMU's own DMA writes (invalidate_and_set_dirty). Dirty ring off (rig never sets dirty-ring-size). Every cut also runs delta::sync_changed (live RAM file vs shadow); any changed page not reported dirty = MISS with GPA, supervisor fails. Writers: CPU stores (txn workload), virtio-net RX DMA (client traffic). Positive control: planted clear-one-dirty-bit before the copy.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0024: the positive control exists: poc-a2-drop-page drops one changed page from a batch and the full-state oracle names its GPA (in just e2e, outcome in acceptance/oracle.expected). Ground truth for dirty-log coverage: delta::sync_changed over the shared RAM file vs a shadow (pages a bitmap missed = pages the compare finds that the bitmap did not mark). Compare only on a cut that resumes (supervisor --epochs N --reference FILE): the last-cut-without-cont variant hid torn cuts because later batches heal them.

Done as PoC-C's cross-check (TASK-0022). Mode: KVM dirty bitmap (manual protect) via QEMU DIRTY_MEMORY_MIGRATION (memory_global_dirty_log_sync + physical_memory_snapshot_and_clear_dirty), which also holds QEMU's own DMA writes; dirty ring off. hyp H-2ed433a2 + criterion F-d5ff6922 recorded before any run. Positive control: poc-c-clear-dirty-bit (QEMU drops one dirty bit before the copy) is named by the cross-check (missed-page 0x19b0000) and the full-state oracle. Result: 0 misses over 54 cross-checked soak cuts plus e2e/oracle runs with CPU stores (txn server) and virtio-net RX DMA (client traffic); reported-but-equal ~17 pages per cut (64 reported vs 47 changed p50). Assessed supported (0.8), scoped: 1 vCPU, vhost off, low dirty rate, no other writers (no disks, no vhost, no VFIO).
<!-- SECTION:NOTES:END -->

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:33Z

---

PoC review: PoC-A2's (TASK-0024) page compare between two cuts is an independent ground truth for this spike: every page whose content changed must be in the dirty set QEMU reports (reported-but-equal is normal). PoC-C (TASK-0022) now depends on this spike for the choice of dirty-tracking mode.

---
<!-- COMMENTS:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Dirty-log coverage tested as PoC-C's built-in cross-check: no missed page for CPU stores and virtio-net RX DMA; the planted cleared bit is caught by cross-check and oracle. hyp H-2ed433a2 supported (scoped).
<!-- SECTION:FINAL_SUMMARY:END -->
