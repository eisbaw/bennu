---
id: TASK-0126
title: 'SMP pause above 5 ms: per-vCPU run_on_cpu handoffs at the cut'
status: To Do
assignee: []
created_date: '2026-12-14T19:24:36Z'
updated_date: '2026-12-15T22:31:41Z'
labels:
  - perf
  - wave-5
dependencies: []
priority: low
ordinal: 124000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0082 (eval/comparison.md 'Pause: the monitor's byte-at-a-time read'): at 1 GiB / 4 vCPUs the fused-kv/pocj-kv pause p50 is 4.4-7.5 ms after the monitor and virtio fixes; the per-vCPU run_on_cpu handoffs (kvmclock's TSC read on stop, the register read in the save, KVM_KVMCLOCK_CTRL on resume) cost about 1-2 ms there and are serial per vCPU. Tried and dropped: kvmclock reading all registers at stop (no gain shown, worse at 4 vCPUs under higher load). Candidates: issue the per-vCPU work with async_run_on_cpu and wait once (parallel, not serial), or skip KVMCLOCK_CTRL for a millisecond pause.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Pause split at 1 GiB / 4 vCPUs before and after, ~3 runs
- [ ] #2 SMP fused-kv pause p50 at or below 5 ms, or the floor named with numbers
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium: the only open task on the pause itself; SMP guests are in the MVP (1-4 vCPUs).

COMPASS review 2026-12-16 (549de2d). Out of MVP scope (PRD non-goal: more than one vCPU in v1; MVP checklist).
<!-- SECTION:NOTES:END -->
