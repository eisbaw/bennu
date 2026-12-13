---
id: TASK-0013
title: Review wave-1 findings into the PRD
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:29Z'
updated_date: '2026-12-13T12:33:45Z'
labels:
  - review
  - wave-1
dependencies:
  - TASK-0008
  - TASK-0010
  - TASK-0016
  - TASK-0017
  - TASK-0018
  - TASK-0019
  - TASK-0020
  - TASK-0021
  - TASK-0022
  - TASK-0023
  - TASK-0024
ordinal: 13000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Bring the spike and PoC outcomes together before planning more. Update PRD decisions, pitfalls and staged design with what the spikes and PoC showed; move superseded text to the rejected/deferred table. Fencing stays an open decision, deferred until local failover works (PRD Decision 10). Produce a short recommendation of the direction to take next, with the solution options considered. No implementation.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Every spike's hyp assessment is reflected in the PRD or explicitly left open with a reason
- [x] #2 Open decisions list matches reality (closed ones moved to Decisions)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Read PRD/TESTING, hyp assessments, done-task summaries, prior-art; update PRD decisions/open list/pitfalls/staged design/rejected table; add Direction after wave 1; fold TASK-0006 note into TESTING.md if accurate; lint+test; commit explicit paths.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0006: TESTING.md lists 'a reply after the kill came from the primary's node' as FAIL, but any frame from the primary after the kill already fails the INVALID precondition; acceptance/FORMATS.md v1 reports it as INVALID primary-emitted-after-kill and uses FAIL reply-not-via-promoted for replies via any other non-promoted node. Fold into TESTING.md if agreed.

forward-carried from TASK-0020 (for the PRD): decision 8 measured (hyp H-51135aef): default = cut on external observation (output), with the plug's own backlog as trigger and a stall watchdog. 'When it makes sense' as written degenerates without pipelining (the supervisor only decides once the previous batch is acked, so the dirty-volume arm never decides); measured as 'cut 10 ms after each release' it ships 2-2.5x periodic on an idle guest. On-idle needs a host-side idle signal (vCPU thread schedstat) and is no better than periodic on hold. The output policy's cost is one checkpoint per transaction and, under a RAM-heavy guest, 1.2-1.4x periodic's bandwidth (squash keeps the batch at the working set). The netlink gate driver (0.4 ms/epoch vs 8-14 ms with tc spawns) is what makes per-output cuts affordable; the PRD's in-QEMU egress queue would also remove the 0.5 ms backlog poll.

Sources: backlog TASK-0017..0024, 0021/0010 parking notes, hyp status (all spike/PoC hypotheses), scratchpad prior-art notes. Facts checked against them: progression table (A 72/22MB/204/1.58s, A2 11.5/0.52/40/~0.25s, C 12.9/0.39/40, D 6.7/0.40/11-16), promotion ~11 ms (A2 redo 2.3 + load 8), migrate-incoming one-shot (A2 probe), dirty-log no misses scoped (H-2ed433a2), decision 2 ACK = staged whole + parent-checked + committed + applied to RAM file (A2 receiver), decision 8 output default (H-51135aef), PoC-B not needed (0021 park note), gaps from TASK-0043 and poc.rs oracle doc (device state transport-only). Hyp coverage (AC1): H-2ed433a2 -> decision 1 + pitfall; H-8cd0aef7 (falsified on cost) + H-2e089945 + H-4ab51b6f -> sch_plug pitfall, tc rejected row; H-48db9898, H-ea606f71, H-8f2a11f4 -> measured table + retransmit pitfall; H-eb2505c5, H-848ef626, H-2c11fe8e, H-1824b70d -> decision 12, table; H-51135aef, H-1a3ef9fe, H-7d3f81f8, H-2f716015 -> decision 8; H-b87cb530, H-ea44b12a -> announce pitfall. Left open with reason: gaps G-4be7da3c/G-b200882f (silence cost) -> known gap + option A; G-0e45b8c0 (sch_plug late block, argued not reproduced) -> sch_plug is a PoC gate, open decision 1; rig hyps H-d09b4b46 (untested) and H-bc6a543f/G-17297099 are rig robustness, not spikes (TASK-0014/0037); E-2e08368e COLO paused secondary untested -> moot, PoC-B not needed. TASK-0006 forward note: already folded in TESTING.md by 0152a39 (INVALID for any primary frame after kill, FAIL reply-not-via-promoted); no change. TESTING.md fixed: checkpatch is not in just lint (TASK-0043); wave-1 scope said no checkpoint protocol, now PoCs. Open decisions renumbered: 1 = output gate (new), 2 = fencing (kept as 2 so TASK-0012's reference stays right); old 1 closed as decision 13.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PRD updated with wave-1 results: measured progression PoC-A -> A2 -> C -> D (pause 72 -> 11.5 -> 12.9 -> 6.7 ms; 22 -> 0.52 -> 0.39 MB per cut; hold 204 -> 40 -> 40 -> 11-16 ms; failover 1.58 s -> ~0.25 s, client RTO floor); resident standby role; stage-2 cut order and standby redo/ACK; decision 1 (dirty bitmap mode), 2 (ACK = staged whole, parent-checked, committed, applied to the standby RAM file), 8 (output-triggered default), 10 (condition met, fencing open), new 12 (resident standby, outside-QEMU receiver) and 13 (fork cut; closes old open decision 1). Open decisions: 1 output gate implementation (new), 2 fencing. Pitfalls and rejected/deferred rows added. 'Direction after wave 1': known gaps, options A-D, recommendation A + TASK-0011 in parallel, then B, then lab fencing; D deferred. TESTING.md: checkpatch not in lint; wave-1 scope corrected; TASK-0006 note already folded.
<!-- SECTION:FINAL_SUMMARY:END -->
