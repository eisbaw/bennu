---
id: TASK-0163
title: >-
  Hot path: coalesced apply on the standby, buffer reuse on both sides, cut file
  without O_TRUNC
status: To Do
assignee: []
created_date: '2026-12-15T19:46:21Z'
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
- [ ] #1 Before/after on fused-kv, pocj-kv and the writer (~3 runs, interleaved): pause parts, sup CPU/cut, standby apply ms, hold; oracle equal; no regression on a clear link
<!-- AC:END -->
