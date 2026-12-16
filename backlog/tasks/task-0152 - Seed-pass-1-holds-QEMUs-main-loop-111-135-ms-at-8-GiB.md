---
id: TASK-0152
title: Seed pass 1 holds QEMU's main loop 111-135 ms at 8 GiB
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T23:22:51Z'
updated_date: '2026-12-16T07:41:07Z'
labels:
  - perf
  - mvp
dependencies: []
priority: medium
ordinal: 150000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by TASK-0135 (eval/comparison.md 'Output through the seed'). With output no longer held through the seed, the longest wait for a guest frame across a live seed at 8 GiB is 59-133 ms, and in every run it is the echo sent during seed pass 1's x-bennu-seed-pass, which holds the BQL for its dirty sync (14-35 ms) and the index scan of 2M pages (91-92 ms). The guest's frames cannot reach the tap meanwhile. 128 MiB is unaffected (under 8 ms). Candidates: scan the snapshot outside the BQL, or split pass 1 into slices.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Longest wait across a live seed at 8 GiB (seed-hold, eval-fused-kv-m8192-ls2 and rejoin-full-m8192, 3 runs) within 2x the steady hold p99
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0155: not folded in. TASK-0155 changed the supervisor's pass loop (seed_end: passes until small / not shrinking / the --live-seed cap); this task's 91 ms is inside the fork's qmp_x_bennu_seed_pass (migration/bennu.c): the ctz scan of the snapshot into a 2M-entry GArray plus the 16 MB index write, all on the main thread (dropping the BQL would not help: the tap's frames need the main loop itself). Idea for pass 1 after x-bennu-restart: every bit is set and the supervisor filters pass 1 by the RAM file's data ranges and zero pages anyway, so an 'index: false' argument could skip the scan and the write and let the supervisor take all pages; keep the index for the delta rejoin's pass 1 (its tracked set is not all of RAM). The dirty sync (14-35 ms at 8 GiB) stays.

Fix (c92f269, qemu 168a84b): x-bennu-seed-pass is a coroutine QMP command; dirty sync + snapshot stay under the BQL, the bitmap walk and index write run on the thread pool (thread_pool_submit_co) while the coroutine yields. Chose this over the forward note's 'index: false' because it keeps the interface and also covers the delta rejoin's pass 1. Measured (load 2.2-3.6, 3 runs each): eval-fused-kv-m8192-ls2 longest wait 126/106/55 -> 26/37/26 ms, steady p99 15.2-16.5 after; rejoin-full-m8192 125/60/96 -> 29/29/19 ms. Pass 1 main-loop hold was sync+walk 62-127 ms, now the sync alone 26-36 ms. AC1 (within 2x steady p99) holds in 5 of 6 runs: fused seed 2 37.1 vs 31.6, the dirty sync -> TASK-0180. Biting check seed-pass-hold (e2e timed lane): old fork red 128.9 ms, new green 35.0 ms. Gotcha: the walk takes longer on the worker (95-99 ms); it delays only the QMP reply and other dispatcher commands.

Gate run 1 on c92f269 failed: seed-pass-hold's eval cell got gate oracle unknown-frame (an echo reply at the switch 24 us after the install stamp: the FORMATS 'Gate gaps' install window, hit because the pinger started at guest boot). Fix: poc.rs and rejoin.rs start the seed pinger after the queue install. seed-pass-hold 3/3 after (15.7, 25.7, 34.2 ms, load 5-8).

AC1 closed through TASK-0180 (Done, not reworded): with the dirty clear in 256 MiB chunks, the longest wait across an 8 GiB live seed is 3.1/3.3/1.7 ms in eval-fused-kv-m8192-ls2 (2x steady p99 22-27 ms) and 7.1/8.0/13.5 ms in rejoin-full-m8192 at load 60-77: within 2x the steady hold p99 in all 6 runs.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Seed pass 1's walk off the main loop (this task) and its dirty clear in chunks (TASK-0180): the longest wait across an 8 GiB live seed is within 2x steady hold p99 in every run.
<!-- SECTION:FINAL_SUMMARY:END -->
