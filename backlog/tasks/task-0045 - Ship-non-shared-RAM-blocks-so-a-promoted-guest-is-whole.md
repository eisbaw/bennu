---
id: TASK-0045
title: Ship non-shared RAM blocks so a promoted guest is whole
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:34:57Z'
updated_date: '2026-12-13T13:56:18Z'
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
- [x] #1 Reboot journey (in e2e): after a PASS failover the rig sets the promoted QEMU to reset on reboot (set-action) and issues system_reset; a boot counter or serial banner count of 2 proves a real reboot; a fresh client with a new nonce gets N acks (pre-reboot IDs are not checked). Without the fix the same journey fails with a named reason (no-boot-after-reset, or QEMU exited), shown red first
- [x] #2 acceptance/ lists the reference machine's non-shared blocks (from info ramblock), each marked static or mutable; an unlisted block fails the run. The oracle reads them through a non-migration path (pmemsave or dump-guest-memory, path named per block); planted drop-rom-byte picks a byte that differs from the standby's content (plant-void check otherwise) and is reported as <block> +<offset>
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed: branch task-0045-roms (37091dc acceptance, b1a62bd code), merged --no-ff 1dee6c1. Fork: 33bea261ab virtio-net reset fix, 05edd978e5 blocks shipping + x-remus-load-blocks. Gate: just e2e on the merged tree (identical to the branch tip) exit 0, selftest 37 checks, 192 unit tests; just lint exit 0 on the acceptance commit.
Non-shared blocks of the reference machine (info ramblock): pc.bios 0x40000, pc.rom 0x20000, /rom@etc/acpi/tables 0x20000 (used; max 2 MiB), /rom@etc/table-loader 0x1000, /rom@etc/acpi/rsdp 0x1000; no option-ROM block of its own (linuxboot sits in pc.rom). Shared: ram0.
Design: x-remus-cut blocks=true (supervisor: on the seed, with skip-zero) writes name/length/contents per non-shared block between pages and device state and clears their bits; later cuts fail if any of those bits is set (checked after the sync, before the shared block is cleared, so nothing is lost and the retry fails the same way). Keyed by ram-block name; x-remus-load-blocks checks each length and that every non-shared block is present. Receiver keeps the section as file 'blocks' (atomic write, never dropped); promote_resident loads it for PoC-C/D before migrate-incoming. Batch header gained a blocks field (PoC-A2 sends 0: its stock stream carries ROMs).
Found on the way: QEMU crashed (SIGSEGV, timer_del(NULL) in virtio_net_reset, core in target/t45/red-reboot-1/vm-standby) on system_reset of any standby loaded with announce-rounds 0: post_load frees the announce timer. Fork fix 33bea261ab; TASK-0057 to offer it upstream.
AC1: poc-c-reboot green (target/t45/green-reboot-1 and e2e): failover PASS, then set-action reboot=reset, system_reset; standby console shows the ready line (2 boots in all: primary 1 + standby 1); fresh client with a new nonce 5 of 5 acks. Red first (promotion without x-remus-load-blocks, a temporary local edit; target/t45/red-reboot-2): 'no-boot-after-reset: no remus-guest: listening on standby console within 30s'. The first red attempt (target/t45/red-reboot-1) died on the virtio crash instead, which is now named qemu-exited-after-reset by the scenario.
AC2: acceptance/ramblocks.expected lists the five blocks, static (pc.bios, pc.rom) or mutable (ACPI blobs), path pmemsave 0xfffc0000 (pc.bios) or proc-mem (QEMU memory at the HVA from info ramblock, /proc/<pid>/mem: the others are not mapped in guest physical space, so pmemsave/dump-guest-memory cannot reach them; pc.rom hides behind shadow RAM once the BIOS ran). check_block_list fails on an unlisted block (unit test asserts the message). poc-c-oracle: all five rom-equal after loading blocks + device state. poc-c-drop-rom-byte: 'planted-drop-rom-byte pc.bios +0x14200', oracle 'rom-differs pc.bios +0x14200 ... bytes 1', outcome names-dropped-rom-byte; plant void if the shipped block equals the standby's own. Gotcha: pmemsave is refused while the standby is INMIGRATE, so the oracle loads the device state first (no cont) and the plant reads the standby's own bytes via proc-mem.
Limits: mutable blocks are treated as read-only after the seed (TASK-0056); one ROM oracle path (proc-mem) reads QEMU's own memory, so it is independent of migration but not of QEMU's RAMBlock bookkeeping; the reboot journey checks boot and service, not that the rebooted guest equals a fresh boot.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-C ships the non-shared RAM blocks (BIOS, pc.rom, ACPI blobs) once in the seed batch, by block name, and fails a later cut that finds one dirty; the standby loads them before its device state. A promoted guest now reboots (poc-c-reboot in e2e; red first: no-boot-after-reset). The ROM oracle checks info ramblock against acceptance/ramblocks.expected and compares each block via pmemsave or QEMU memory at its HVA; the drop-rom-byte plant is named as pc.bios +0x14200. Also fixed a stock virtio-net crash on reset after an announce-rounds 0 load.
<!-- SECTION:FINAL_SUMMARY:END -->
