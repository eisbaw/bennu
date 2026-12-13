---
id: TASK-0007
title: Full-state comparison oracle
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-13T14:39:47Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0003
  - TASK-0004
ordinal: 7000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD oracle 1 / invariant 5; TESTING.md 'Oracle independence'. PoCs are RAM-only, so the state is RAM + CPU/device state. Capture RAM through a path independent of QEMU's RAM-save code (host-side read of a file/memfd memory backend, or dump-guest-memory); device state via the migration stream parsed with QEMU's scripts/analyze-migration.py. Compare two captures and report every difference with its location. Ignore-list (kvmclock/TSC and similar) lives in acceptance/ with a reason per entry. Disk comparison is out of scope until disks are back in scope.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Two captures of the same paused VM compare equal
- [x] #2 A byte flipped in the live guest (gdbstub or guest helper) is reported with its guest address; a changed device field is reported by name
- [x] #3 Round trip: capture A, restore into a second paused QEMU, capture B; A equals B modulo the documented ignore-list
- [x] #4 A fixture shows a device-field difference not on the ignore-list still fails
- [x] #5 Blind spots (state not visible to any capture path) listed in acceptance/
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Scoped (A2 needs): oracle.rs ram_diff by guest address (q35 below-4G mapping, asserted) and dev_diff via analyze-migration.py -d state + Rust JSON flattener; remus-rig ram-diff/dev-diff CLI; unit fixtures (flipped byte -> GPA, changed field -> name); real-stream bite inside poc-a2-oracle.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Scope-down (orchestrator, per COMPASS + owner steer 'core PoCs'): build only what TASK-0024/0017 need: RAM-file byte compare by guest address and device-blob field diff, biting on a flipped byte and a changed field. AC3 (round trip into a second QEMU), AC5 (blind-spot list) and ignore-list exhaustiveness move to TASK-0014; uncheck/ignore them here.

Scoped implementation (in 1f6c101, together with TASK-0024 since they share main.rs/lib.rs): crates/remus-rig/src/oracle.rs. RAM: ram_diff over two RAM images read host-side from memory-backend-file files (independent of QEMU's RAM-save code), every differing page reported as 'ram-differs <gpa> byte <first differing byte>'; gpa() maps the RAM-file offset to the guest physical address for q35 and refuses RAM that q35 splits around 4 GiB (>= 0xb0000000) instead of mis-mapping it (128 MiB: offset == GPA). Device: dev_diff runs QEMU's scripts/analyze-migration.py -d state (python3 -I, from the qemu/ submodule; works on device-only x-ignore-shared streams) and flattens its JSON with a minimal Rust parser into section/field[i] paths; 'dev-differs <path> <a> <b>'. CLI: remus-rig ram-diff A B [--limit N], remus-rig dev-diff A B (exit 1 on any difference).
Bites: unit fixtures oracle::a_flipped_byte_is_reported_with_its_guest_address, oracle::a_changed_device_field_is_reported_by_name; live: poc-a2-drop-page (a page missing on the standby reported with its GPA, in just e2e) and poc-a2-oracle (same cut equal, a later cut differs by named fields such as timer (0)/cpu_ticks_offset, apic (6)/initial_count_load_time). AC1 met in the scoped sense: captures of the same paused cut (primary vs standby RAM file, primary vs kept device state) compare equal. AC2 met: a byte differing in the live guest's RAM (dropped from a batch) is reported with its guest address; a changed device field by name. AC4 met trivially: there is no ignore-list yet, so every field difference fails, and the fixture shows a changed field failing by name; the ignore-list itself (with a fixture that a field off the list still fails) moves to TASK-0014 with AC3 (round trip) and AC5 (blind-spot list), unchecked here per the scope-down.
Known gaps: no ignore-list (kvmclock/TSC/timer fields differ between any two cuts, so compare device state only at the same cut); the non-shared RAM blocks inside the device stream (ROM/BIOS, ~200 KB) are listed by -d state with their sizes only, not compared byte for byte; a device-only load writes one guest page (kvmclock, 0x198a000): compare a standby's RAM before it loads (poc-a2-oracle does).

AC3 and AC5 closed by TASK-0047 (merge d9bde8b): AC3, every PoC journey captures the primary's device state at a cut (A), loads it into the paused standby, re-saves it (B) before cont, and A equals B modulo acceptance/devstate.ignore; AC5, acceptance/BLINDSPOTS.md.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Scoped oracle for PoC-A2 (oracle.rs; remus-rig ram-diff/dev-diff): RAM compared page by page by guest physical address (q35 below 4G, split refused), device state via analyze-migration.py -d state flattened to named fields. Bites: unit fixtures plus poc-a2-drop-page (dropped page named by GPA) and poc-a2-oracle (resumed cut equal, later cut differs by named fields), both in just e2e with outcomes in acceptance/oracle.expected. AC3 (round trip into a second QEMU) and AC5 (blind-spot list) unchecked per the scope-down and moved to TASK-0014, with the ignore-list.
<!-- SECTION:FINAL_SUMMARY:END -->
