---
id: TASK-0057
title: Offer the virtio-net reset fix upstream
status: To Do
assignee: []
created_date: '2026-12-13T13:47:59Z'
updated_date: '2026-12-14T22:20:48Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
priority: low
ordinal: 57000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fork commit 33bea261ab (qemu remus branch): virtio_net_reset() calls timer_del(n->announce_timer.tm) after virtio_net_post_load() freed the timer for announce-rounds 0, so system_reset or a guest reboot of a VM loaded that way crashes QEMU (SIGSEGV, backtrace in TASK-0045 notes). Independent of Remus. Needs the owner's Signed-off-by and approval before anything leaves the machine; check whether upstream master already guards it.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Owner-only (needs Signed-off-by and approval before anything leaves the machine). Does not affect wave 3 functionally; the fork keeps the fix either way.
<!-- SECTION:NOTES:END -->
