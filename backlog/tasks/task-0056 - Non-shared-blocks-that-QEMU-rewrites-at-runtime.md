---
id: TASK-0056
title: Non-shared blocks that QEMU rewrites at runtime
status: To Do
assignee: []
created_date: '2026-12-13T13:47:58Z'
updated_date: '2026-12-13T17:54:20Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
ordinal: 56000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0045 ships non-shared RAM blocks once (seed) and fails any later cut that finds one dirty. ACPI blobs (/rom@etc/acpi/tables, table-loader, rsdp) are rebuilt by QEMU when the firmware reads them after a reset, and could be rewritten by runtime events (hotplug); on the primary that would end protection with 'read-only RAM block ... was written'. Not seen in the PoC runs (no hotplug, no reset on the primary). Decide: re-ship dirtied mutable blocks in the next batch (receiver replaces its blocks file atomically) or keep failing loudly; acceptance/ramblocks.expected already marks them mutable.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority low-medium: any wave-3 journey that resets or reboots the primary guest (or hotplugs) can rewrite ACPI blobs and end protection with 'read-only RAM block was written'. Not seen yet.
<!-- SECTION:NOTES:END -->
