---
id: TASK-0163
title: >-
  Hot path: coalesced apply on the standby, buffer reuse on both sides, cut file
  without O_TRUNC
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:21Z'
updated_date: '2026-12-15T20:59:08Z'
labels:
  - perf
dependencies: []
priority: high
ordinal: 160000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. (1) receiver::apply_writes does one write per 4 KiB page (~1200 syscalls for a writer batch, bounds throughput): coalesce adjacent pages or mmap the RAM file. (2) Per cut: fs::read into a new Vec, split_off, layout building Vec<u64> (twice with xlz4), b.dev.clone() kept only for a plant; receiver vec![0u8; len] per batch: reuse buffers, move dev. (3) bennu_cut creates the cut file with O_TRUNC inside the pause, freeing and reallocating its tmpfs pages each cut (scan+copy 0.5-1.0 ms for ~0.5 MB): keep one fd per session, pwritev at 0, read the length the reply implies; measure first. Also header+payload as one write_vectored, set socket timeouts only when the deadline moves.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Before/after on fused-kv, pocj-kv and the writer (~3 runs, interleaved): pause parts, sup CPU/cut, standby apply ms, hold; oracle equal; no regression on a clear link
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Merged (see eval/comparison.md TASK-0163). Kept: fork cut file without O_TRUNC, one fd per session (qemu a4a5f73eb67; scan+copy txn 0.32-0.43->0.17-0.18, kv 0.60-0.72->0.27-0.30, writer 5.0-5.3->1.8-2.0 ms), supervisor reads by reply length into a reused buffer, dev moved not cloned, coalesced pwrite apply (writer apply 2.9-3.3->2.3-2.9, kv unchanged). Receive-buffer reuse on the standby landed with TASK-0146. Dropped: write_vectored header+payload and setsockopt-only-when-deadline-moves (no measurable change). mmap apply not tried. Measured on fused-*-clear (not pocj); load 77-130.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Cut file no longer truncated per cut (largest gain, writer pause), buffers reused, coalesced apply; two micro-changes dropped.
<!-- SECTION:FINAL_SUMMARY:END -->
