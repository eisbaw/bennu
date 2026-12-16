---
id: TASK-0183
title: 'Dead uplink: say stepping-down in the heartbeat so the standby claims at once'
status: To Do
assignee: []
created_date: '2026-12-16T11:35:09Z'
labels:
  - wave-4
  - perf
dependencies: []
priority: low
ordinal: 179000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0132 steps a primary down on a dead client uplink by silencing its heartbeats; the probe is still answered, so the standby waits out SILENT_BOUND (200 ms) before it claims: partition-client-cut measured fault to next reply 268-275 ms, of which about 200 ms is that wait. A heartbeat word like QEMU_GONE (TASK-0133) saying 'uplink down' would let the standby and the witness act at once (about 60-80 ms). Only if the failover budget needs it: the silence path is the decided cheapest form.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 partition-client-cut fault to next reply under 120 ms in 3 runs, the witness still refusing a standby with its uplink down (partition-client-cut-standby-down PASS)
<!-- AC:END -->
