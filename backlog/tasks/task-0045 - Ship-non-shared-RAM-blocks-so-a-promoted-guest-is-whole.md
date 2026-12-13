---
id: TASK-0045
title: Ship non-shared RAM blocks so a promoted guest is whole
status: To Do
assignee: []
created_date: '2026-12-13T12:34:57Z'
updated_date: '2026-12-13T12:38:59Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 45000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD gap 1. x-remus-cut skips non-shared RAM blocks (BIOS and option ROMs), and the paused standby frees its ROM data at startup without refilling it, so a promoted guest that reboots finds no BIOS. Ship each non-shared block once, in the seed batch, and fail loudly if one is ever dirtied (ROMs are read-only). Key blocks by ram-block name, not file offset. Traps: machine_args passes -no-reboot, so set the reboot action at runtime; a reboot wipes the RAM-only store and breaks the TCP connection; the standby re-runs its own fw_cfg kernel and command line.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Reboot journey (in e2e): after a PASS failover the rig sets the promoted QEMU to reset on reboot (set-action) and issues system_reset; a boot counter or serial banner count of 2 proves a real reboot; a fresh client with a new nonce gets N acks (pre-reboot IDs are not checked). Without the fix the same journey fails with a named reason (no-boot-after-reset, or QEMU exited), shown red first
- [ ] #2 acceptance/ lists the reference machine's non-shared blocks (from info ramblock), each marked static or mutable; an unlisted block fails the run. The oracle reads them through a non-migration path (pmemsave or dump-guest-memory, path named per block); planted drop-rom-byte picks a byte that differs from the standby's content (plant-void check otherwise) and is reported as <block> +<offset>
<!-- AC:END -->
