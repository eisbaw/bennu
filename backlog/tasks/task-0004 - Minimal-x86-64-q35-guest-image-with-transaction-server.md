---
id: TASK-0004
title: Minimal x86-64 q35 guest image with transaction server
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-12T22:41:48Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0003
  - TASK-0006
ordinal: 4000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Reference workload guest (TESTING.md acceptance signal). Small kernel via linuxManualConfig from a committed config (tinyconfig + virtio-pci/blk/net, serial console, no modules), static busybox and a static Rust transaction server as init. Server appends records in the TASK-0006 format to the raw virtio-blk device with O_DIRECT + fsync and replies only after fsync returns. QEMU command line: pinned pc-q35-X.Y, pinned -cpu, -nodefaults -no-user-config, explicit devices, fixed cache mode; guest RAM 128-256 MiB. Fresh disk image per run.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just recipe boots the guest under KVM with QEMU_BIN and serves transactions over virtio-net
- [ ] #2 Offline lister (from TASK-0006) reads IDs from the disk image; a planted image with one acknowledged ID removed is reported
- [ ] #3 A blkdebug-injected flush error makes the server refuse to acknowledge (it does not reply success)
- [ ] #4 Full QEMU command line is generated in one place and recorded in run artifacts
<!-- AC:END -->
