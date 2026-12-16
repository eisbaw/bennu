---
id: TASK-0110
title: >-
  Heartbeat sender stalls under host load: real-time heartbeat thread or a
  sender off the guest host's CPUs
status: To Do
assignee: []
created_date: '2026-12-14T05:54:59Z'
updated_date: '2026-12-16T08:21:34Z'
labels:
  - hardening
  - wave-4
  - parked
  - mvp
dependencies: []
priority: medium
ordinal: 109000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0109. At host load ~100 the supervisor's heartbeat thread waits for a CPU (send gaps of 34-39 ms logged; per-second largest receive gap p99 31 ms, max 39 over 285 windows); a stall past the 50 ms timeout is a false detection. With the witness on every path that is a spurious failover (fence, grant, takeover), not two servers. The heartbeat band and the drain cannot help (the heartbeat was not sent). Options for the lab: SCHED_FIFO for the heartbeat thread (needs CAP_SYS_NICE outside the rig's user namespace), a heartbeat source that does not share the guest host's CPUs (BMC, NIC), or a longer timeout at a failover cost. Measure with the 'heartbeat-gaps' receiver lines and the supervisor's late-heartbeat lines.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 On a host where the scheduling class can be set: false detections at load ~100 over 120 runs, heartbeat thread default against SCHED_FIFO (or CPUSchedulingPolicy in the unit)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0114: on this shared host, pinning the sender alone to one CPU did not help (46-59 ms run-queue waits from other jobs on that CPU; no cpuset delegated). Some false detections had the sender blocked rather than runnable (0 run-queue wait; one most likely in send_to), so SCHED_FIFO alone would not cover every case. The supervisor now logs send-us for a slow send: check it first. Successor hypothesis H-28268fb8.

forward-carried from TASK-0113: a kernel-answered ICMP confirm step now refuses claims while the primary's kernel answers (0/120 false detections at load ~100 vs 3/120; on the rig only, one kernel for both nodes). The sender's scheduling still matters for a real separate host and for the cap (3 refusals ~ 200 ms).

forward-carried from TASK-0072: the probe's refusal cap is now SILENT_BOUND (200 ms since the last heartbeat); a sender stall past 200 ms on a live kernel is a spurious failover. QEMU's own stalls are judged by schedstat progress (detect::Stall), not by time.

Fable backlog refinement 2026-12-14: medium: a false detection is a spurious failover of a healthy guest. The rig cannot raise priority; on real hosts the systemd unit can (TASK-0139). Measure there.

Fable backlog refinement 2 (2026-12-15): note for TASK-0150: if the heartbeat to the witness is sent by the same thread as the heartbeat to the standby, a sender stall silences both detectors at once and the second detector adds nothing against this failure. Either two senders or accept it and say so; the kernel-answered probe stays the guard.

forward-carried from TASK-0150: the supervisor now runs two heartbeat senders (standby, witness), own threads and sockets, one process. Observed at load ~85: both threads stalled 30-52 ms together (some with ~0 run-queue wait, i.e. blocked), and a witness refusal with the holder heard 49.6 ms before (its own sender almost timed out). The ICMP probe was kept in front of the witness for this reason. SCHED_FIFO for both threads is the lab question.

forward-carried from TASK-0177: the mechanism exists. BENNU_HEARTBEAT_RTPRIO=<1..99> (rtprio.rs) puts the supervisor's heartbeat senders and the standby's detector thread in SCHED_FIFO; bennu-node.service sets 10; units-test shows the detector at FF 10. The rig cannot use it (RLIMIT_RTPRIO hard 0), so the 'default vs SCHED_FIFO at load ~100 over 120 runs' measurement needs a host where the env var can be set (the lab, or a root rig run with the variable exported). Proxy only so far: cyclictest at 10 ms in a loaded 2-vCPU VM, p99 1.5-2.0 ms -> 0.09-0.14 ms in 3 of 4 pairs, no gain when the host itself was at load ~88.
<!-- SECTION:NOTES:END -->
