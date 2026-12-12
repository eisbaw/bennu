---
id: TASK-0004
title: Minimal x86-64 q35 guest image with transaction server
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0001
ordinal: 4000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The reference workload (TESTING.md acceptance signal) needs a guest. Nix-built small Linux kernel + initramfs for q35, virtio-blk disk and virtio-net, running a server that fsyncs each numbered transaction to disk before replying. Data on disk must be readable afterwards to check which IDs survived.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just recipe boots the guest under KVM with the flake QEMU and serves transactions over virtio-net
- [ ] #2 A tool lists transaction IDs present on the guest disk image offline
- [ ] #3 Server replies only after fsync returns (checked by reading the code path, noted in task notes)
<!-- AC:END -->
