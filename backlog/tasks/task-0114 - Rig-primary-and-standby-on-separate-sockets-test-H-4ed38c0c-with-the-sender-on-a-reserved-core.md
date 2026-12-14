---
id: TASK-0114
title: >-
  Rig: primary and standby on separate sockets; test H-4ed38c0c with the sender
  on a reserved core
status: To Do
assignee: []
created_date: '2026-12-14T06:25:31Z'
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
- [ ] #1 Stress runs at load ~100 with the sender on an unloaded core; every heartbeat gap classified by run-queue delay; H-4ed38c0c assessed in hyp with that evidence
- [ ] #2 Pause/hold baseline for fused/pocj with socket pinning recorded in eval/comparison.md
<!-- AC:END -->
