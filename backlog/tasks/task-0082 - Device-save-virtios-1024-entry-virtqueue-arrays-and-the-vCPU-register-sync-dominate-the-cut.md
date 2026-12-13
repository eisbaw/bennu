---
id: TASK-0082
title: >-
  Device save: virtio's 1024-entry virtqueue arrays and the vCPU register sync
  dominate the cut
status: To Do
assignee: []
created_date: '2026-12-13T21:17:29Z'
updated_date: '2026-12-13T21:53:23Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 82000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0080's profile (vmstate_downtime_save and vm_state_notify tracepoints, txn workload): with vmdesc off and ICH9 chip_config as one buffer, the device save is still 2.5-5.7 ms (load dependent), virtio-net alone 1.2-2.5 ms: vmstate_virtio saves several VIRTIO_QUEUE_MAX (1024) VirtQueue struct arrays (ring state, ring size, packed) one field put at a time. cpu_synchronize_all_states() before the first section costs about 1.3 ms. Options: save only the used queues (a stream-format change, so the standby must be the fork too), or a cheaper put path for struct arrays. Needed for txn pause p50 <= 5 ms.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Per-device save profile before and after on the txn workload
- [ ] #2 txn pause p50 at or below 5 ms, or the floor named with numbers
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
COMPASS: merged with TASK-0085 as one 'pipeline speed floor' item and parked. The targets were missed by milliseconds on a loaded host, and the PRD metric is takeover time, not pause.
<!-- SECTION:NOTES:END -->
