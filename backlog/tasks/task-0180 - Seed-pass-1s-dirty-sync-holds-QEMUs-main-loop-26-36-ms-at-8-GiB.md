---
id: TASK-0180
title: Seed pass 1's dirty sync holds QEMU's main loop 26-36 ms at 8 GiB
status: Done
assignee:
  - '@claude'
created_date: '2026-12-16T06:17:36Z'
updated_date: '2026-12-16T07:41:14Z'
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
- [x] #1 Longest wait across a live seed at 8 GiB (eval-fused-kv-m8192-ls2, rejoin-full-m8192, 3 runs) within 2x the steady hold p99 in every run
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Measure seed pass 1's main-loop hold split into KVM_GET_DIRTY_LOG sync vs snapshot+KVM_CLEAR_DIRTY_LOG; then clear in chunks with a main-loop yield between them (coroutine), or name the floor; seed-pass-hold red->green on the sync hold; 3+ runs per side.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Measured first (temporary timing print, 3 runs, load 3.6-4.3): of seed pass 1's 35 ms main-loop hold at 8 GiB, KVM_GET_DIRTY_LOG + merge 3.2-3.7 ms, snapshot + KVM_CLEAR_DIRTY_LOG 32.0-32.5 ms: the clear write-protects every page after KVM_DIRTY_LOG_INITIALLY_SET (hyp H-1a156d6a, supported). Not the ioctl floor: chunkable. Fix (fork 6049deb): snapshot and clear in 256 MiB chunks, aio_co_schedule + qemu_coroutine_yield between them; the read stays one step. Longest echo wait across the seed, eval-fused-kv-m8192-ls2, 3 runs per side: before 26.8/32.7/32.7 ms (steady p99 14.9/13.0/15.8; 2 of 3 missed 2x), after 3.1/3.3/1.7 (p99 11.1/13.7/11.6), load 3-4; at load ~80: 8.6. rejoin-full-m8192 after, load 60-77: 7.1/8.0/13.5 (no steady hold of its own; within 2x the fused p99). Sum of sync+clear fell 35 -> 16 ms too (not investigated). Bite: seed-pass-hold now judges echoes in flight during seed pass 1's command only (pinger::longest_within) and fails at half its sync-us; old fork red 24.3 vs 26 ms, new green 4.5 vs 20. First gate run on 10a1a16 failed: the run-wide max (20.6 ms, the first cut's stopped pause at load ~80) tripped a rule that judged the whole seed; fixed by the window (517815a). The same gate run also failed fence-delayed-ack-no-fence (no seed pass on that path; primary went sole 1.06 s into the planted 1.5 s ack delay): hyp H-3554be84, untested. Gate 2 on a2de7a4: just e2e exit 0, wall 309 s, load 62 -> 59 (65 checks). release-check OK.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Seed pass 1's main-loop hold at 8 GiB was KVM_CLEAR_DIRTY_LOG of every page (32 of 35 ms); the fork clears in 256 MiB chunks with the main loop between them. Longest echo wait across an 8 GiB live seed 26.8-32.7 -> 1.7-3.3 ms (load 3-4), within 2x steady p99 in every run; seed-pass-hold bites on the sync now.
<!-- SECTION:FINAL_SUMMARY:END -->
