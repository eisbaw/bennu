---
id: TASK-0180
title: Seed pass 1's dirty sync holds QEMU's main loop 26-36 ms at 8 GiB
status: To Do
assignee: []
created_date: '2026-12-16T06:17:36Z'
labels:
  - perf
  - mvp
dependencies: []
ordinal: 176000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by TASK-0152. After the bitmap walk moved off the main loop, the longest guest-frame wait across an 8 GiB live seed is 19-37 ms, and the rest is seed pass 1's dirty sync (memory_global_dirty_log_sync + snapshot of the 8 GiB slot) under the BQL. One run of six (37.1 ms) missed TASK-0152's bound of 2x steady hold p99 (31.6 ms). Candidates: KVM dirty-log manual protect with chunked KVM_CLEAR_DIRTY_LOG, or skip the sync on pass 1 right after tracking starts (every bit is set already). Measure first; eval/comparison.md 'Seed pass 1 off the main loop'.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Longest wait across a live seed at 8 GiB (eval-fused-kv-m8192-ls2, rejoin-full-m8192, 3 runs) within 2x the steady hold p99 in every run
<!-- AC:END -->
