---
id: TASK-0155
title: >-
  Live seed: passes until the dirty set is small, not a fixed count; first-cut
  pause bounded on a slow link
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T23:27:26Z'
updated_date: '2026-12-16T02:48:41Z'
labels:
  - mvp
  - perf
dependencies: []
priority: medium
ordinal: 152000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-15 (code read of supervisor.rs live_seed; not run). --live-seed N runs exactly N passes; the first cut then ships whatever the last pass left dirty with the guest stopped. Measured only on veth at about 200 MB/s (pass 2 takes 10-36 ms, first-cut pause 4-16 ms at 8 GiB). On a real link pass 1 takes bytes/bandwidth (160 MB at 1 Gbit about 1.3 s, at 100 Mbit about 13 s), the guest dirties RAM for all of it, pass 2 carries that, and the stopped first cut carries what the guest wrote during pass 2: with N fixed at 2 the pause grows with the link's slowness and the guest's write rate, unbounded. A guess for scale (writer workload, 100 Mbit): a first-cut pause of hundreds of ms. Change: repeat passes while the returned dirty count is above a threshold and shrinking, cap the count, and log the reason the loop ended; --live-seed N stays as the cap. Applies to first protection and every re-protection (TASK-0138).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 fused-kv-m8192 live seed on a link shaped to 1 Gbit and to 100 Mbit with the writer running, 3 runs each: first-cut pause before (2 passes) and after; after is within 3x the steady pause p50 or the run names why it did not converge
- [x] #2 poc-c-live-seed-oracle still equal with the converging loop (the existing oracle and skip-pass plant unchanged)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Pure seed_end: stop when a pass is small (<=256 pages), stops shrinking, or hits --live-seed N (cap). Log seed-end reason. 2. eval link 100m. 3. Measure eval-fused-kv-m8192-{1g,100m}-ls2 (before, 2 passes) vs -ls8 (converging), 3 runs each. 4. poc-c-live-seed-oracle + skip-pass plant still right.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Built: supervisor::seed_end (pure): a live seed ends after a pass that finds <= SEED_SMALL (256) pages ('small'), no fewer than the pass before ('not-shrinking'), or reaches --live-seed N, now a cap ('cap'); logged 'seed-end <pass> reason <why> pages <n>'. The skip-pass plant skips whichever pass ends the seed. Eval modifier 100m (netem 100 Mbit). Oracle journeys' cap 2 -> 8.
Measured (eval/comparison.md 'Live seed until it converges'): 8 GiB, seeds 1-3, one run at a time, load 41-100. Before = ls2, after = ls8, same binary.
- kv 1 Gbit: first cut 151-194 -> 0-24 pages; pause 4.9-11.6 -> 4.2-10.1 ms; steady p50 4.0-7.4. End small at pass 3.
- kv 100 Mbit: 913-1024 -> 287-321 pages; pause 10.4-18.9 -> 8.5-19.1; steady 3.6-13.1. End small (1), not-shrinking (2) at pass 6-8.
- writer 100 Mbit: 1099-1113 -> 1100-1102 pages (hot set floor); pause 6.2-9.3 -> 9.7-21.8; steady 6.0-15.4. End not-shrinking at pass 5.
AC1: met as worded: every after-run within 3x its steady p50 except writer-100m seed 3 (21.8 vs 6.3 = 3.5x), which ended naming not-shrinking. Honest reading: the pause did not improve: the review's 'hundreds of ms' did not show on these workloads, because what a pass leaves saturates at the hot set and copying ~1000 pages at the cut costs ~1 ms; the loop shrinks what the first cut carries where the set still shrinks, and names why when it cannot.
AC2: met: poc-c-live-seed-oracle, -skip-pass, poc-c-reseed-oracle, -skip-pass pass with the loop (cap 8). Limit: at 128 MiB on veth pass 2 is already small (126-133 pages), so these journeys still run two passes: the oracle has not judged a 3+ pass seed; the unit test covers the rule, the 8 GiB evals ran up to 8 passes (no oracle there).
Not sustainable cells: at 100 Mbit kv and writer replicate more than the link carries; writer runs never reached the kill ack (exit 1); kv seed 1 deadlocked on the rig's witness blip + lease read: TASK-0175 filed. The seed and first cut precede both.
TASK-0152 not folded: its cost is in the fork's seed-pass (scan + index write on the main thread), not the pass loop; forward note left there.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Live seed converges: passes until small (256 pages), not shrinking, or the --live-seed cap, with the reason logged. First cut carries 3-10x fewer pages where the dirty set still shrinks; the first-cut pause stays 4-22 ms (unchanged: it was never page-bound on these workloads). Oracles and plant pass. TASK-0175 filed (rig schedule deadlock on slow links); TASK-0152 not folded (fork-side cost).
<!-- SECTION:FINAL_SUMMARY:END -->
