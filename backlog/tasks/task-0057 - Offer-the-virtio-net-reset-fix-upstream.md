---
id: TASK-0057
title: Offer the virtio-net reset fix upstream
status: To Do
assignee: []
created_date: '2026-12-13T13:47:59Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
ordinal: 57000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fork commit 33bea261ab (qemu remus branch): virtio_net_reset() calls timer_del(n->announce_timer.tm) after virtio_net_post_load() freed the timer for announce-rounds 0, so system_reset or a guest reboot of a VM loaded that way crashes QEMU (SIGSEGV, backtrace in TASK-0045 notes). Independent of Remus. Needs the owner's Signed-off-by and approval before anything leaves the machine; check whether upstream master already guards it.
<!-- SECTION:DESCRIPTION:END -->
