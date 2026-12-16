---
id: TASK-0152
title: Seed pass 1 holds QEMU's main loop 111-135 ms at 8 GiB
status: To Do
assignee: []
created_date: '2026-12-14T23:22:51Z'
updated_date: '2026-12-16T02:32:00Z'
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
- [ ] #1 Longest wait across a live seed at 8 GiB (seed-hold, eval-fused-kv-m8192-ls2 and rejoin-full-m8192, 3 runs) within 2x the steady hold p99
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0155: not folded in. TASK-0155 changed the supervisor's pass loop (seed_end: passes until small / not shrinking / the --live-seed cap); this task's 91 ms is inside the fork's qmp_x_bennu_seed_pass (migration/bennu.c): the ctz scan of the snapshot into a 2M-entry GArray plus the 16 MB index write, all on the main thread (dropping the BQL would not help: the tap's frames need the main loop itself). Idea for pass 1 after x-bennu-restart: every bit is set and the supervisor filters pass 1 by the RAM file's data ranges and zero pages anyway, so an 'index: false' argument could skip the scan and the write and let the supervisor take all pages; keep the index for the delta rejoin's pass 1 (its tracked set is not all of RAM). The dirty sync (14-35 ms at 8 GiB) stays.
<!-- SECTION:NOTES:END -->
