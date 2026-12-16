---
id: TASK-0177
title: Heartbeat scheduling class in the node unit
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-16T04:07:05Z'
updated_date: '2026-12-16T08:14:51Z'
labels:
  - hardening
  - mvp
dependencies: []
priority: low
ordinal: 173000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0139 (its description asked for it; not done). TASK-0110: the heartbeat threads share a process with the supervisor; under host load a starved heartbeat thread causes a false failover. Set a scheduling class for the heartbeat (CPUSchedulingPolicy/Nice in bennu-node.service, or per-thread inside the supervisor) once a measurement shows it matters on the lab hosts.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Measured on a loaded host: false-suspect rate or heartbeat gap p99 with and without the setting
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
BENNU_HEARTBEAT_RTPRIO puts the supervisor's heartbeat senders and the standby's detector thread (only them) in SCHED_FIFO; bennu-node.service sets it; fail fast if set and refused. Proof: units-test checks the detector thread's class; load measurement of a periodic thread with and without FIFO in the NixOS VM.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed: BENNU_HEARTBEAT_RTPRIO (rtprio.rs) puts the supervisor's two heartbeat senders and the receiver's detector thread, only those, in SCHED_FIFO; bennu-node.service sets 10. Not CPUSchedulingPolicy on the unit (would make QEMU's vCPUs real-time). Set but refused = error at start; unset = unchanged (the rig: RLIMIT_RTPRIO hard 0, cannot raise). units-test: the node's cgroup holds exactly one non-TS thread, detector FF 10 (green; red with the unit's Environment line removed: subtest times out). Not covered by units-test: the supervisor's heartbeat senders (no primary in that VM); they use the same spawn path. Measurement, proxy only (AC1 NOT checked): cyclictest -i 10000 (the heartbeat period) in a 2-vCPU NixOS VM with 8 CPU hogs (VM load ~7), 60 s per cell, 4 pairs: SCHED_OTHER p99 8.7/1.9/1.5/2.0 ms, SCHED_FIFO 10 p99 9.7/0.09/0.14/0.10 ms; max 36.5/3.8/14.5/17.5 vs 36.2/0.5/12.2/3.7 ms; no wakeup >40 ms late in any cell. The first pair ran at host load ~88, where host preemption of the vCPUs dominated both. Not measured: the real heartbeat gap or false-suspect rate on a loaded bare-metal host (the lab, TASK-0110). Gate on 3f19611: just e2e exit 0, wall 454 s, load 80 -> 103; release-check OK (395 s); units-test exit 0 (231 s).
<!-- SECTION:NOTES:END -->
