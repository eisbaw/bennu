---
id: TASK-0110
title: >-
  Heartbeat sender stalls under host load: real-time heartbeat thread or a
  sender off the guest host's CPUs
status: To Do
assignee: []
created_date: '2026-12-14T05:54:59Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 109000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0109. At host load ~100 the supervisor's heartbeat thread waits for a CPU (send gaps of 34-39 ms logged; per-second largest receive gap p99 31 ms, max 39 over 285 windows); a stall past the 50 ms timeout is a false detection. With the witness on every path that is a spurious failover (fence, grant, takeover), not two servers. The heartbeat band and the drain cannot help (the heartbeat was not sent). Options for the lab: SCHED_FIFO for the heartbeat thread (needs CAP_SYS_NICE outside the rig's user namespace), a heartbeat source that does not share the guest host's CPUs (BMC, NIC), or a longer timeout at a failover cost. Measure with the 'heartbeat-gaps' receiver lines and the supervisor's late-heartbeat lines.
<!-- SECTION:DESCRIPTION:END -->
