---
id: TASK-0056
title: Non-shared blocks that QEMU rewrites at runtime
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T13:47:58Z'
updated_date: '2026-12-15T21:37:47Z'
labels:
  - hardening
  - wave-2
  - parked
  - mvp
dependencies: []
priority: high
ordinal: 56000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0045 ships non-shared RAM blocks once (seed) and fails any later cut that finds one dirty. ACPI blobs (/rom@etc/acpi/tables, table-loader, rsdp) are rebuilt by QEMU when the firmware reads them after a reset, and could be rewritten by runtime events (hotplug); on the primary that would end protection with 'read-only RAM block ... was written'. Not seen in the PoC runs (no hotplug, no reset on the primary). Decide: re-ship dirtied mutable blocks in the next batch (receiver replaces its blocks file atomically) or keep failing loudly; acceptance/ramblocks.expected already marks them mutable.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Journey: the guest resets (reboot) while protected; cuts go on after it (no 'read-only RAM block' failure), and a failover after the reboot passes the checker
- [x] #2 The promoted guest's non-shared blocks equal the primary's at the promoted cut (blocks compare), with a reboot before that cut
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Journey poc-c-reboot-protected (reboot the protected primary before the client, failover, blocks compare, promoted reboot); red on the old fork; fix in the fork: a cut that finds a non-shared block dirty ships them all again; plant reship-rom-byte for the blocks compare.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority low-medium: any wave-3 journey that resets or reboots the primary guest (or hotplugs) can rewrite ACPI blobs and end protection with 'read-only RAM block was written'. Not seen yet.

Fable backlog refinement 2026-12-14: raised to high and given ACs: a real guest reboots. If a reset on the protected primary rewrites the ACPI blobs, the next cut fails with 'read-only RAM block was written', the supervisor ends and the gate holds: a guest reboot becomes an outage. Not yet seen because no journey resets the primary under protection (TASK-0045 rebooted a promoted guest, which is not tracking). Run AC 1 first: if it already passes, close with the journey as the regression check.

Red (old fork, seed 1): the first cut after system_reset failed twice with "read-only RAM block '/rom@etc/acpi/tables' was written at +0x0", supervisor exit 1. Fix (fork bc8334f2c46): a cut that finds any non-shared block dirty writes them all again (as the seed), dirty bits cleared only on success; the receiver already replaced its blocks file for any batch with a blocks section. Measured: the reset writes back the same bytes (probe: all rom-equal before vs after reboot), 532612 bytes once per reboot. So the blocks compare (AC2) alone cannot tell the re-shipped copy from the seed's: plant poc-c-reship-rom-byte flips the last byte of the re-shipped section and the compare names exactly it (rom-differs /rom@etc/acpi/rsdp +0xfff bytes 1, 3 of 3). poc-c-reboot-protected PASS 4 of 4 (seeds 1-3 + e2e; primary reboot 355-580 ms, 8.8 s wall); it replaces poc-c-reboot in e2e (+1.9 s), both in just reboot. Gap: the blocks file is replaced before the commit, so a primary lost in between leaves E-1 with E's blocks (equal bytes after a reset; hotplug untested).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
A guest reboot under protection no longer ends it: the fork ships the non-shared blocks again in the cut that finds them dirty. Journey poc-c-reboot-protected (in e2e) and plant poc-c-reship-rom-byte (just reboot).
<!-- SECTION:FINAL_SUMMARY:END -->
