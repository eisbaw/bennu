---
id: TASK-0114
title: >-
  Rig: primary and standby on separate sockets; test H-4ed38c0c with the sender
  on a reserved core
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T06:25:31Z'
updated_date: '2026-12-14T09:13:03Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 113000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). The host is dual-socket: cpuset + membind the primary side to socket 0, the standby to socket 1, the load generators to a third set; arms with the heartbeat thread alone on a reserved core. A measurement, not a design change: separates 'the design false-promotes' from 'the load generator starves one thread', and gives a more honest pause/hold baseline before lab hardware. Log the sender's run-queue delay (/proc/<tid>/schedstat) per heartbeat so every gap is classified, since 0/66 vs 2/66 is not significant. Related: TASK-0110.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Stress runs at load ~100 with the sender on an unloaded core; every heartbeat gap classified by run-queue delay; H-4ed38c0c assessed in hyp with that evidence
- [x] #2 Pause/hold baseline for fused/pocj with socket pinning recorded in eval/comparison.md
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Rig: BENNU_PIN_PRIMARY / BENNU_PIN_STANDBY wrap every command in that node's namespace in taskset -c (memory follows by local allocation). 2. Supervisor: log each heartbeat sent >3 periods late with its run-queue wait from /proc/thread-self/schedstat; BENNU_PIN_HEARTBEAT pins the heartbeat thread to one CPU. 3. Interleaved stress at load ~100, arms unpinned / split / split-hb, ~30 runs each. 4. Pause/hold baseline fused/pocj pinned vs unpinned. 5. hyp assess H-4ed38c0c.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Rig: BENNU_PIN_PRIMARY / BENNU_PIN_STANDBY (taskset -c on every command in that node's namespace; memory follows by local allocation, checked via numa_maps), BENNU_PIN_HEARTBEAT=<cpu> (heartbeat thread alone). Supervisor logs each heartbeat >3 periods late with run-queue wait and major faults, a send_to over one period (send-us), and its silence since the last send when it returns (at-exit). Only taskset is available: cgroup v2 delegates cpu but not cpuset, so no CPU is free of the host's other jobs.
Stress (TASK-0109 method, load p50 ~100, 3 cells, interleaved): batch 1 seeds 1-10, batch 2 seeds 11-20 (busy loops in their own user scope); 60 runs per arm in all. False detections: unpinned 2/60, split 0/60, split-hb 3/60. Sender gaps >30 ms: 48, all classified (46 cpu, 2 other, 0 fault). Kill -> next reply p50 equal across arms. Table and per-false-detection classes in eval/comparison.md 'Socket split and a sender core under host load'.
Gotchas: (1) an earlier batch re-pinned the busy loops with taskset -p on the timeout PID, which never reaches its already-forked sh child: the loops floated in every arm. It is left out of the table, but its 2 false detections are in the hyp evidence. (2) The TASK-0109 false-promotion test ('heard before ack K') flagged a true pocj detection whose last heartbeat was 1 ms before the ack; it now needs >1.5 periods (same TASK-0109 counts). (3) A stall that ends in supervisor exit was never logged; that is why the at-exit line exists.
hyp: H-4ed38c0c falsified (too narrow): one false detection had no sender gap >50 ms (H+1 stamped but not heard; next gap 46 ms, 0 wait = blocked, likely in send_to). Successor H-28268fb8. H-1cedc1c5 (cgroup weight dilution) falsified. Pinning NOT made the default: no measurable gain. Pause/hold baseline: pinned not quieter (eval/comparison.md).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Rig can pin each node side to a socket and the heartbeat thread to one CPU (opt-in env); the supervisor classifies every late heartbeat. 180 stress runs at load ~100 over two batches: pinning gave no measurable gain (false detections 2/0/3 of 60; kill->reply equal), so it is not the default. H-4ed38c0c falsified as too narrow (successor H-28268fb8); pause/hold baseline with pinning recorded.
<!-- SECTION:FINAL_SUMMARY:END -->
