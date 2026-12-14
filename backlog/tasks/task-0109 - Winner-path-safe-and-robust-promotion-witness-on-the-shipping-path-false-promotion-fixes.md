---
id: TASK-0109
title: >-
  Winner path: safe and robust promotion (witness on the shipping path,
  false-promotion fixes)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T04:38:22Z'
updated_date: '2026-12-14T06:09:37Z'
labels:
  - poc
  - wave-4
dependencies: []
ordinal: 108000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Developing the winning configuration (fused cut, PoC-J, witness+fence, xlz4 on non-local links, output-bg, PoC-F opt-in). Under host load the 50 ms detector false-promotes (12 of 39 PoC-F eval runs), and the shipping path still promotes without the witness (TASK-0092), so a false detection there can mean two servers. (1) Confirm or refute hyp H-174fae63: after a false self-promotion the standby still committed and acked the old primary's next batch (the detector appears to drop its apply lock when it returns). Fix it at the root if confirmed. (2) Put the witness and fence on the shipping path (TASK-0092), so a false detection costs availability (the live primary is fenced), never safety. (3) Make detection robust to load without giving up much failover time: heartbeats on their own unshaped path, not queued behind batches (TASK-0104); and/or require N consecutive misses or a timeout tied to recent heartbeat jitter. Measure the false-promotion rate under load against kill-to-next-reply.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 H-174fae63 assessed with evidence; if confirmed, a plant/journey shows the standby acking after a promotion attempt (red) and the fix (green)
- [x] #2 The shipping journey (poc-c-production or equivalent) promotes through the witness and fence; a planted 'promote without grant' gives FAIL two-emitters or promoted-before-fence
- [x] #3 False-promotion rate under heavy host load (a stress run at load around 100) measured before and after the detection change, together with kill -> next reply; recorded in eval/comparison.md
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1) H-174fae63: receiver test red (batch acked after the detector's stop returns), then a sticky acks-stopped flag under the apply lock; real-run evidence from stress runs. 2) --heartbeat requires --witness; detect/production journeys start witness+fence agent; a fence of a node the rig already killed is logged as a note (kill stays the one authority change); new plant fence-promote-without-grant replaces poc-detect-early-detector; poc-detect leaves the gate. 3) heartbeats get their own unshaped prio band on shaped links; stress before/after at load ~100; N-miss/jitter only if needed. Record in eval/comparison.md.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
H-174fae63 confirmed (eval receiver.log: committed 142 1.6 ms after self-promoted 141) and fixed at the root: receiver::stop_acks sets a sticky flag under the apply lock; serve refuses later batches ('refused <E> acks-stopped'). Red df7fe70 ('committed 2' in receiver::tests::no_batch_is_acked_after_the_detector_stopped_acks), green 1e7aa62; in a real false detection after the fix the primary's batch 140 was refused.
Checker rule choice: in a kill run the agent's fence of the already killed primary is logged as 'note fence-after-kill <node>' (RigLogFile tracks the kills it logged), so the kill stays the one authority change; the checker is unchanged. Known gap (FORMATS.md): a promotion between kill and that fence is not judged by the checker (a killed primary cannot emit); the rig checks fence note < RARP and grant < self-promoted in the run (poc::granted_before_promoted).
Journeys: fence-promote-without-grant (receiver --plant promote-before-grant) FAIL promoted-before-kill, replaces poc-detect-early-detector (removed with its plant); poc-detect left the e2e list (poc-c-production covers detection plus grant). Net one journey fewer.
Detection: heartbeats in their own prio band on shaped links (scratch netns probe at 1 Mbit: 2 ms vs 1589 ms behind 195 KB); detector expires only on an empty socket ('late-heartbeat'). Stress at load ~100: false promotions 3/48 before, 2/66 after, not significant; large gaps are sender stalls (hyp H-4ed38c0c, TASK-0110). N misses / jitter-tied timeout considered, not adopted (see eval/comparison.md).
Gotchas: (1) a fence run's fault stamp lands after tc returns, 100+ ms late at load, so 'detected before the fault' over-counts false promotions; use the last heard heartbeat vs the trigger ack (TASK-0073). (2) the eval harness still kills on ack 150 after a false detection, so such a run is INVALID rig-log-inconsistent (fence + kill), not a system failure. (3) the liveness bound (250 ms) fails occasionally at load >= 100 (282, 407 ms); the grant adds about 14 ms.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
H-174fae63 confirmed and fixed at the root (sticky acks-stopped flag; red df7fe70, green 1e7aa62). Every detector promotes only through the witness's grant; in kill runs the fence of the dead primary is a rig note (fence-after-kill), so the checker is unchanged; poc-c-production checks grant/fence order in the run; fence-promote-without-grant gives FAIL promoted-before-kill (replaces poc-detect-early-detector; poc-detect out of e2e). Heartbeats in their own band on shaped links; detector expires only on an empty socket. Stress at load ~100: false promotions 3/48 -> 2/66 (not significant; outcome now a fenced spurious failover, never two servers); kill -> next reply in eval/comparison.md. Merge 13ff249, just e2e exit 0 (63 checks).
<!-- SECTION:FINAL_SUMMARY:END -->
