---
id: TASK-0034
title: 'Hardening: guest boot contract and QEMU smoke robustness'
status: To Do
assignee: []
created_date: '2026-12-13T04:44:44Z'
updated_date: '2026-12-13T08:14:47Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 34000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Review findings from TASK-0004 (MPED), deferred as polish:
- The guest boot contract (boot parameter names remus_ip, remus_port, remus_forget_seq and the 'remus-guest: listening' ready line) is written by remus-rig qemu.rs / rig.rs and parsed by crates/remus-guest with no shared definition; only e2e catches drift. Move it into a small pure module in remus-wire (remus-guest keeps its single dependency) with a round-trip unit test.
- The planted forget-seq in remus-guest matches on seq only and assumes the newest record is the one just ACKed; with a second connection it can miss (fails loudly in the scenario, since the expected missing-id does not appear). Have serve_one report the ACKed record and forget exactly that one.
- qemu::block_device is a substring deny-list that only guards the generator in its own tests and misses some devices (vhost-user-blk, usb-bot, -machine pflash0=). Replace with a golden test of the full guest_args vector, and a runtime query-block on the real VM once VMs have a QMP socket.
- vm::smoke reads QEMU stdout/stderr only after exit; large output would block QEMU until the timeout, and a failed QMP write loses stderr. Read both on threads.
- The guest's Nix source is all of crates/, so any rig or harness edit rebuilds remus-guest and the initrd in the gate (seconds today). Narrow only if it grows.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Boot contract defined once and round-trip tested
- [ ] #2 Planted forget removes exactly the record ACKed on that connection
- [ ] #3 No-block-device property checked by a golden argv test and by query-block on a running guest VM
- [ ] #4 Smoke check cannot block on full pipes
<!-- AC:END -->
