---
id: TASK-0178
title: Trim the shipped QEMU closure
status: To Do
assignee: []
created_date: '2026-12-16T04:07:08Z'
labels:
  - hardening
dependencies: []
priority: low
ordinal: 174000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0139: .#bennu's closure is about 415 MiB, of which the qemu-bennu output is about 345 MiB (firmware blobs for every machine, keymaps, docs). nix copy to a lab host is fine at that size; trim (disable docs, keep only the q35/SeaBIOS/virtio-net ROMs the node uses) if it ever matters.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Closure size before and after; the units test and a lab smoke still pass
<!-- AC:END -->
