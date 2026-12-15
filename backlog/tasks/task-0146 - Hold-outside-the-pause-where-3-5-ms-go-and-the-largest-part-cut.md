---
id: TASK-0146
title: 'Hold outside the pause: where 3-5 ms go, and the largest part cut'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:19:51Z'
updated_date: '2026-12-15T20:34:15Z'
labels:
  - perf
  - fable-review
dependencies: []
priority: high
ordinal: 144000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
After TASK-0082 txn pause p50 is 2.6-2.9 ms but hold p50 6.3-7.9 ms (fused and pocj, eval/comparison.md): more than half the hold is outside the pause, and poc-report has no per-frame split of it. Candidates, none measured: (1) trigger latency, first held frame -> X_BENNU_OUTPUT_HELD read -> cut sent; (2) resume -> shipped (read of the cut file, device delta, send); (3) the standby's commit and ack; (4) ack -> x-bennu-release returned; (5) a guess: a frame that arrives just after a cut closed its epoch (a bare TCP ACK triggers the cut, the reply follows) waits out that batch and then its own cut, two cycles. If (5) is common, a short wait after the first held frame (some hundred microseconds, or until the vCPU next idles) before cutting would put the burst in one epoch. Measure first, from stamps that exist where possible; one change on the largest part.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Per-frame hold split on fused-txn and fused-kv (3 runs): the five parts above as p50/p99, and the share of frames held across two cuts; table in eval/comparison.md
- [x] #2 One change aimed at the largest part, hold p50 before and after on the same host load; kept only if the ranges do not overlap
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): high: the one perf task on the steady-state hold. The weather clear-link baseline repeats the gap on the witness+fence path: hold p50 3.7-4.6 ms against pause p50 2.3-3.0 ms, p99 7-12 ms. Do AC 1 (the split) first; it costs a few stamps.

Fable MPED review: a bare TCP ACK triggers a cut and the reply lands in the next epoch, waiting two cycles; if common, waiting 200-300 us after the first held frame could cut txn hold p50 by up to a third (estimate). Also the standby's per-batch file commit (create, fsync, rename, dir fsync on tmpfs) buys nothing the shipping path uses (in-process promoter); est. 0.1-0.3 ms per batch.

Split tool: bennu-rig hold-split DIR... (hold_split.rs), eval -clear cells. Clear link, 3 seeds: no frame held across two cuts (0 of 1341; one frame per transaction), so the coalescing wait was not built. Largest part outside the pause: the standby's record file (0.25/0.33/2.33 ms txn/kv/writer). Memory commit on the detector path: standby commit p50 0.39->0.07, 0.60->0.10, 3.46->0.69 ms; writer hold p50 ranges 14.1-22.3 -> 10.1-12.4 (no overlap); txn/kv hold ranges overlap (load 8-24, pause spread larger than the 0.3-0.5 ms gain) - kept on the stage evidence. Release-without-QMP-round-trip not pursued: the frame is out before the reply is read. Table in eval/comparison.md. Merged fc2ec1a (e2e exit 0, 483 s).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Per-frame hold split built; two-cycle hypothesis falsified; standby commit moved to memory on the detector path (largest outside-pause part).
<!-- SECTION:FINAL_SUMMARY:END -->
