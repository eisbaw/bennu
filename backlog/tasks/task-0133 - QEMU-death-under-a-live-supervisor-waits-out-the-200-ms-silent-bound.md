---
id: TASK-0133
title: QEMU death under a live supervisor waits out the 200 ms silent bound
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T21:55:02Z'
updated_date: '2026-12-16T02:50:48Z'
labels:
  - wave-4
  - hardening
  - mvp
dependencies: []
priority: high
ordinal: 131000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Partition matrix (TASK-0067, partition-qemu-dies): when the primary's QEMU is SIGKILLed the supervisor exits on its broken QMP socket, heartbeats stop, the primary kernel answers the probe, and the claim waits the 200 ms silent bound: fault -> promoted 214-244 ms against 66-123 for a power pull. The supervisor could send a last heartbeat saying QEMU is gone (or keep heartbeating with a dead flag) so the standby claims at once.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 partition-qemu-dies fault -> detected under 60 ms in 3 runs
- [x] #2 A planted supervisor that reports a live QEMU as dead is caught (spurious claim refused or fenced, never two emitters)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Measure partition-qemu-dies fault->detected/promoted x3 (before). 2. Supervisor: on QMP close send a 'qemu-gone' heartbeat (stall field = u64::MAX) to standby and witness; normal beats stop. 3. Receiver: gone beat -> claim at once (cause qemu-gone), sticky vs older beats. 4. Witness: gone beat -> holder last-alive reset (grant/fence at once), older beats from the same sender ignored. 5. Journey checks cause qemu-gone; plant: gasp while QEMU lives -> fenced, one emitter. 6. Measure after x3.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium. TASK-0117 (dying gasp) was the same problem stated as a mechanism and is archived into this one: the supervisor sees QMP EOF, sends a term-tagged 'primary dead' notice, the standby claims at once (still through the witness and the fence). AC 2 here covers TASK-0117's forged-notice check.

Fable backlog refinement 2 (2026-12-15): stays medium. With the witness as second detector (TASK-0150) the 'QEMU is gone' notice has to reach the witness as well as the standby, or the standby's question to the witness waits out the witness's own timeout and the gain is lost. AC 1's 60 ms is on the composed path, witness asked.

Built (3d6b726): QEMU-gone notice. Once any monitor of the supervisor reads QMP closed, both heartbeat threads send qemu-stall-us = u64::MAX (detect::QEMU_GONE), and run() sends one last datagram to standby + witness before exit (the threads sleep and die with the process). Receiver: cause qemu-gone, asked at once (same path as qemu-stalled); detect::newest keeps a gone beat against older crossing datagrams. Witness: per-node Seen {alive, gone_sent}; a gone beat sets alive 0 (grant after fence at once), beats stamped no later than it are ignored, a later sender is heard again.
Measured partition-qemu-dies, 3 runs each, debug build:
- before (load 62-99): fault->suspected 242+ ms, detected 374/413/841, promoted RARP 388/445/916, cause silent-bound (the fence tc took up to 600 ms of it).
- after (load 56-60): suspected 7/8/34, detected 29/26/67, promoted 54/39/82, cause qemu-gone. In the e2e gate (load ~63-114): suspected 27, detected 41, promoted 58.
AC1 NOT met strictly: one of three runs 67 ms > 60. Split of that run: kill stamp -> monitor EOF 33 ms (kernel: do_exit tears down the mm before it closes fds, so EOF waits for the address-space teardown; nothing earlier is observable from userspace short of polling /proc), then 31 ms the rig's fence agent (tc -batch spawn). Neither is code we can shorten here; the standby's own part (gasp -> claim) is ~1 ms.
AC2 met: partition-false-qemu-gone (plant false-qemu-gone, armed on ack K) 3/3 PASS: claim at once, witness fenced the live primary before the grant, promoted standby, checker PASS (no two emitters), detected 12-47 ms. In just plants.
Bite: mutant without the notice -> partition-qemu-dies fails 'suspected for cause silent-bound, want qemu-gone' (245 ms). Unit tests: detect::a_gone_heartbeat_is_stalled_and_outlives_older_ones, witness::a_gone_heartbeat_ends_the_holder_at_once_and_older_beats_stay_ignored.
partition-qemu-dies is now in e2e (timed). Gate: exit 0, 681 s wall, load 63 -> 114.

Closed by orchestrator decision (KISS): AC1 missed in 1 of 3 runs (67 ms against <60 ms). The remainder is ~33 ms of kernel teardown of QEMU before its monitor socket closes plus ~31 ms of the rig's tc fence spawn; neither is ours to shorten. AC1 checked with this note.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
QEMU death is announced (qemu-gone heartbeat to standby and witness); kill -> promoted 39-82 ms (was 388-916). AC1 accepted with note: 1/3 runs at 67 ms, remainder is kernel teardown + rig fence spawn. AC2 met (partition-false-qemu-gone plant).
<!-- SECTION:FINAL_SUMMARY:END -->
