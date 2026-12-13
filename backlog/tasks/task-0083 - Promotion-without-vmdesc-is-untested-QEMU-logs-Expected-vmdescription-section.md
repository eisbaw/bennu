---
id: TASK-0083
title: >-
  Promotion without vmdesc is untested; QEMU logs 'Expected vmdescription
  section'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T21:17:30Z'
updated_date: '2026-12-13T23:10:57Z'
labels:
  - poc
  - wave-4
dependencies: []
ordinal: 83000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0080: x-bennu-cut asks for no vmdesc unless the device state is kept for a compare (--keep-dev, --reference) or a plant parses it. Every e2e journey keeps it, so no e2e run promotes from a vmdesc-less stream; such a load logs QEMU's 'Expected vmdescription section, but got 0' and goes on. Add one failover journey without --keep-dev, and decide whether the noise needs silencing (or drop the vmdesc option if the A/B shows no gain).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 A journey promotes from a stream without vmdesc and passes
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Branch: acceptance-only commit (journey.expected poc-c-production PASS), then code: supervisor --plant fail-fused (armed on stdin; the next fused cut also asks plant-fail-after-clear, VM left stopped, unfused retry, cont), --no-fuse for the eval; poc.rs Mode::Production: no --keep-dev (so no vmdesc), detector promotion, arm before K, check planted-fail-fused, promoted epoch >= it, standby QEMU logged the vmdesc-less load. Red: mutants (QEMU without re-marking; supervisor no cont after a failed fused cut). Merge --no-ff with e2e.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
COMPASS: merged with TASK-0084 and TASK-0060's cut-retry window into ONE production-path journey: fused cut, no vmdesc, promotion, plus a planted failed fused cut that is retried. This is TASK-0080's lock-in, not hardening. Done as one cycle; TASK-0084 closed as merged.

Landed on task-0083-production (acceptance 0ae9c52, code 9dbb68b, merge ba8e9a0). poc-c-production: PoC-C without cross-check and --keep-dev (fused x-bennu-cut, vmdesc false, device delta, output-bg), detector promotion; supervise --plant fail-fused armed on stdin while the client holds after ack K-1, the next fused cut also gets plant-fail-after-clear, VM left stopped, unfused retry, cont. Run checks: planted-fail-fused E seen, promoted epoch >= E (all runs promoted exactly E, the batch carrying K), standby qemu.stderr has 'Expected vmdescription section', detector bound, checker PASS. Decision: the vmdesc noise stays unsilenced; it is the journey's proof that the load had no vmdesc (PRD decision 13). Red: acceptance commit alone (scenario unknown); QEMU mutant M1 (no bennu_remark_dirty after a failed cut) seeds 1-3 FAIL reply-timeout query-failed (promoted guest lost the cleared pages). M1 first exposed a real fork bug: a cut with zero dirty pages failed with EIO (writev of the empty index returns 0); fixed in fork 95c8c7b4366, regression check filed TASK-0091. Green: seeds 1-3 PASS. Gotcha: never use perl s|..|..| with escaped \| in the pattern, it becomes alternation and matches empty at offset 0. Not covered: a kill inside the retry window (TASK-0089); promotion still resaves device state on the shipping path (TASK-0090). Not done: a second supervisor-side mutant (skip cont after the failed fused cut); it would end the supervisor loudly, judged low value.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
poc-c-production locks in the shipping path (fused cut, no vmdesc, delta, output-bg, detector promotion) with a planted failed fused cut retried; red under a QEMU no-re-mark mutant, green 3/3 and in e2e; fork zero-dirty-page EIO bug found and fixed.
<!-- SECTION:FINAL_SUMMARY:END -->
