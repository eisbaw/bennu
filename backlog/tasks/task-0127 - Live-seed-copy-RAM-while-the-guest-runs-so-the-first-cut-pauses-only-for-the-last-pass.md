---
id: TASK-0127
title: >-
  Live seed: copy RAM while the guest runs, so the first cut pauses only for the
  last pass
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T19:26:18Z'
updated_date: '2026-12-14T20:36:17Z'
labels:
  - wave-5
  - perf
dependencies: []
ordinal: 125000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0115/0122: the seed cut reads all of RAM with the guest stopped, 7.4-10.4 s at 8 GiB. Every protection start (and every re-protection after a failover, TASK-0116) pays it. Standard pre-copy: ship all RAM while the guest runs with dirty tracking on, then ship what was dirtied in further passes, then take the first fused cut, which only carries the last pass. Simplest form first: one or two live passes using the existing cut machinery's dirty tracking (or stock migration's RAM iteration into the standby's file), then the normal first cut.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 8 GiB guest: pause of the first protected cut, before/after (~3 runs); total seed time and bytes recorded
- [x] #2 Full-state oracle equal after a failover right after a live seed; a planted 'skip the final pass' is caught by the oracle, shown red then green
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Fork: x-bennu-seed-pass (running VM, before the first cut): start tracking, sync+snapshot-and-clear the shared block, write the dirty page index (optionally non-zero only). Supervisor --live-seed N: N passes, each streamed in chunks as 'seed <pass>' page messages read from the RAM mapping after the clear; the first cut then ships without skip-zero. Receiver writes seed pages straight to the RAM file, refused once a generation is held. Plant skip-seed-pass: last pass cleared but not sent; oracle names it. Eval modifier ls<N>; measure 8 GiB first-cut pause before/after.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Built: fork x-bennu-seed-pass (running VM, before the first cut: start tracking, sync, snapshot+clear, write the index; reads no page); supervisor --live-seed N (eval ls<N>): passes streamed as 'seed <pass>' messages (16384 pages each), pass 1 skips RAM-file holes (SEEK_DATA) and zero pages; receiver writes seed pages straight to its RAM file, refused once a generation is held; first cut after a live seed ships without skip-zero. Plant --plant skip-seed-pass. Journeys poc-c-live-seed-oracle / -skip-pass in e2e (walking writer: its pass-1 pages are the plant's quiet victims; a rewriting writer repaired them and the plant went void on seed 2). 8 GiB: first-cut pause 7.9-10.5 s -> 3.8-16.4 ms, seed total 8.6-11.4 s -> 0.73-1.11 s (eval/comparison.md 'Live seed'). Gotchas: (1) zero check in QEMU held the BQL 7-9 s at 8 GiB and starved the guest (console silent 10 s, guest work/s 1500 -> 335-525); moved to the supervisor. (2) reading the mapping allocates tmpfs holes (8 s); SEEK_DATA fixed it. Not default; known gap: with --preship, nothing (preship refuses before the first cut now).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Live seed (--live-seed N, eval ls<N>): x-bennu-seed-pass in the fork clears the dirty bitmap while the guest runs; the supervisor streams those pages as seed messages (pass 1 skips RAM-file holes and zero pages); the standby writes them into its RAM file before any generation; the first cut ships what the last pass left. 8 GiB: first-cut pause 7.9-10.5 s -> 3.8-16.4 ms, seed total 8.6-11.4 s -> 0.73-1.11 s (3 runs each). Oracle equal at the first cut (128 MiB x3, 8 GiB x1); planted skip-seed-pass named on 3/3 seeds; ls2 eval failovers PASS (fused and pocj, 8 GiB). Gate: just e2e exit 0, 64 checks. Not the default.
<!-- SECTION:FINAL_SUMMARY:END -->
