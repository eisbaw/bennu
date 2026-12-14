---
id: TASK-0144
title: >-
  Storage scope for the MVP: RAM-only guest, or a read-only boot disk identical
  on both hosts
status: Done
assignee: []
created_date: '2026-12-14T22:19:47Z'
updated_date: '2026-12-14T23:29:52Z'
labels:
  - mvp
  - needs-human
dependencies: []
priority: medium
ordinal: 142000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD non-goals keep disks out of the PoCs and say disk replication returns later; the fork refuses nothing here, the rig simply passes no block device (qemu.rs BLOCK_DEVICES check). A first deployment needs a decision: (a) RAM-only guests on an initramfs, as now; (b) a read-only virtio-blk root, the same image on both hosts: no disk state to replicate, but virtio-blk device state enters the stream and reads in flight at a cut must be drained (vm_stop drains block I/O; untested here), and the standby QEMU must open the image without touching it; (c) writable replicated disk: out of the MVP (PRD stage table). Owner decides (a) or (b); writable disks stay a separate wave.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Decision recorded in the PRD non-goals
- [ ] #2 If (b): a journey with a read-only virtio-blk root and a guest reading it during the workload passes the checker and the device-state compare, and a planted cut that skips the drain (or a writable open) is caught or refused
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner decision 2026-12-15: MVP is RAM-only. A read-only boot disk identical on both hosts is later work (file when needed).
<!-- SECTION:NOTES:END -->
