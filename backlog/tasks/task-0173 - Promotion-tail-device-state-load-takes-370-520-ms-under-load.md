---
id: TASK-0173
title: 'Promotion tail: device-state load takes 370-520 ms under load'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T22:31:46Z'
updated_date: '2026-12-16T02:28:32Z'
labels:
  - mvp
  - perf
dependencies: []
priority: high
ordinal: 169000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
COMPASS review 2026-12-16 (549de2d). The standby's device-state load at promotion takes 370-520 ms at host load ~100+ (hyp E-297ee2da) and broke the rig's 250 ms promotion bound in three evals; for milestone 5 (p99 failover) this tail matters more than any p50 work. Record a hyp with a falsifier first (e.g. 'the tail persists with the standby QEMU pinned and its memory pre-faulted'), then find where the time goes (QMP load path, page faults on device memory, BQL waits).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 hyp recorded with falsifier and evidence; device-load p99 at load ~100 before/after the chosen fix (~20 runs), or a falsified hypothesis with the cause named
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. hyp H-cf03e4d5 + falsifier (starvation vs work/faults/blocking). 2. Instrument the promotion's device-state load: per-thread on-CPU, run-queue wait, faults of standby QEMU and of the receiver thread, logged as a device-load line. 3. ~20 promotions at load ~100, attribute the tail. 4. Fix the cause if ours; else close with numbers.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0172: e2e now runs the timed journeys (poc-c-production among them) one at a time after a 4-wide pool; gate run 8 (load ~90, our own busy loops) still missed the 250 ms bound: last heartbeat -> RARP 261 ms.

Instrument (promote.rs, prepare_resident): receiver.log line 'device-load-stat' per promotion: over migrate-incoming -> paused, the standby QEMU main thread's on-CPU, run-queue wait and blocked time, other threads, faults, the poller thread, and the main thread's wchan sampled every 0.5 ms while not runnable ('blocked-in <state><wchan>:<samples>'). Diagnostic only: a failed lookup costs the line.
hyp: H-cf03e4d5 (starvation) recorded with falsifier F-cff26e17 BEFORE measuring; FALSIFIED (A-80e97468). Cause named: H-e5ead024 (recorded after the data, supported 0.75).
Data, partition-qemu-dies, 128 MiB, debug build, device load ms (20 runs per row; p99 of 20 = max):
- 4 rigs at a time, load 56-61: 5-19.
- 4 rigs at a time + 45 busy loops, load 83-112: 7-251; one over 100 (251: wait 90, blocked 155).
- 4 rigs at a time, load 145-160: 13-275; 5 over 100: 275/162/160/203 blocked 129-248 ms in D on rtnl_lock (171-358 samples), 106 = run-queue wait.
- 1 rig at a time, load 144-161: 10-118; rtnl_lock never sampled; worst 118 = 101 ms run-queue wait.
QEMU on-CPU per load: 4-6 ms at every load; blocked otherwise 1-26 ms (__synchronize_srcu, KVM memslots).
Reading: virtio-net's load issues tap ioctls (TUNSETOFFLOAD, TUNSETVNETHDRSZ); __tun_chr_ioctl takes the global rtnl_lock; the other rigs' netns/veth/tc work holds it for 100-250 ms. The 370-520 ms loads in TASK-0173's description came from runs beside other rigs (eval-table and the pre-TASK-0172 e2e pool). e2e already runs the promotion-timed journeys one at a time (TASK-0172). No change to the promotion path: nothing in our code holds or can skip the lock cheaply; on a dedicated host only that host's own network changes contend. Follow-up TASK-0174 (low, lab first): prime the standby tap's offloads before promotion if a lab host ever shows rtnl_lock in device-load-stat. Remaining spread below ~120 ms is host CPU starvation (run-queue wait 50-90% of each load at load 150): not ours to fix on a shared host; on a real host pin/prioritise QEMU (packaging, TASK-0139).
Also likely the same lock: E-297ee2da's slow rig link cuts and fence (tc) under parallel rigs; not measured here.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Hypothesis H-cf03e4d5 (CPU starvation) recorded with falsifier before measuring, falsified by the new device-load-stat instrument: the tail over ~120 ms is rtnl_lock contention from concurrent rigs' netns/veth/tc work, which virtio-net's tap ioctls at load wait behind (4 rigs, load 145-160: max 275 ms, 4 of 5 tails 129-248 ms on rtnl_lock; 1 rig, same load: max 118 ms, run-queue wait only). No promotion-path change; follow-up TASK-0174 (lab first).
<!-- SECTION:FINAL_SUMMARY:END -->
