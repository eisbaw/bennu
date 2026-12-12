---
id: TASK-0004
title: Minimal RAM-only x86-64 q35 guest with transaction server
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-12T22:54:04Z'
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
Reference workload guest. RAM-only: immutable initramfs root, no block devices; all guest state is RAM + device state. Small kernel via linuxManualConfig from a committed config (tinyconfig + virtio-pci/net, serial console, no modules, no block layer needed), static busybox and a static Rust transaction server (TASK-0006 protocol) as init. Server keeps acknowledged records in RAM and answers the checker's ID query. QEMU command line: pinned pc-q35-X.Y, pinned -cpu, -nodefaults -no-user-config, explicit devices (virtio-net, serial); guest RAM 128-256 MiB. Disk support is deliberately out of scope for the PoCs (PRD non-goal).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just recipe boots the guest under KVM with QEMU_BIN and serves transactions over virtio-net
- [ ] #2 Checker's ID query against a running guest lists exactly the IDs acknowledged in that run
- [ ] #3 QEMU command line has no block devices and is generated in one place and recorded in run artifacts
<!-- AC:END -->
