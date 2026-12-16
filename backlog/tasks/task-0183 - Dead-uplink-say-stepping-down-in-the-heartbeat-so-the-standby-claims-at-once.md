---
id: TASK-0183
title: 'Dead uplink: say stepping-down in the heartbeat so the standby claims at once'
status: Done
assignee: []
created_date: '2026-12-16T11:35:09Z'
updated_date: '2026-12-16T11:59:38Z'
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
- [x] #1 partition-client-cut fault to next reply under 120 ms in 3 runs, the witness still refusing a standby with its uplink down (partition-client-cut-standby-down PASS)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Merged 09efa46 (code 43f791a, acceptance comment b52401a). The stepped-down supervisor sends heartbeats with qemu-stall-us UPLINK_GONE (u64::MAX-1) instead of going silent; detect::notice maps it and QEMU_GONE to a cause; standby asks at once (cause primary-uplink-down), witness takes the node as not heard; fence-before-grant and the claimant-uplink-up rule unchanged. partition-client-cut fault to next reply: before 270.7/273.1/268.6 ms (load 16-19), after 74.1/75.9/78.7 ms (load 22-29), e2e run 62 ms to suspected. notice_check bites: with the old supervisor, cause silent-bound at 252 ms -> error. partition-client-cut-standby-down PASS (38-39 claims all refused uplink-down); partition-false-qemu-gone, partition-qemu-dies PASS. just e2e exit 0, 202 s. Known gap: a stale (reordered) notice sent before a newer live beat still marks the node gone at witness and standby: a needless but fenced failover, as for qemu-gone.
<!-- SECTION:NOTES:END -->
