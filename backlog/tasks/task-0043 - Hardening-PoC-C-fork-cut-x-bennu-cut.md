---
id: TASK-0043
title: 'Hardening: PoC-C fork cut (x-bennu-cut)'
status: To Do
assignee: []
created_date: '2026-12-13T11:12:16Z'
updated_date: '2026-12-15T22:31:40Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
priority: low
ordinal: 43000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Consolidated hardening from TASK-0022 (PoC-C), out of PoC scope:
- x-remus-cut clears the dirty bitmap before writing the file: any later error (file create/write) loses dirty pages. Today every supervisor error is fatal, so a new run re-seeds; a retrying caller would need the bits merged back or a forced full re-seed.
- Dirty tracking starts on the first cut and is never stopped; a stock migrate on the same QEMU would stop GLOBAL_DIRTY_MIGRATION at its end and silently blind later cuts. Refuse migrate while remus tracking is on, or use a dedicated flag.
- Non-shared RAM blocks (BIOS/option ROMs, ACPI blobs) are asserted read-only and never sent. The -incoming standby frees ROM data at rom_reset without filling it (loader.c), so after promotion the ROM blocks are zero: a guest reboot on the promoted node would not find a BIOS. Ship ROM blocks once (seed) or let the standby fill them. The oracle does not compare ROM blocks (known gap, oracle.rs).
- The cut writes one syscall per page and runs buffer_is_zero over all RAM on the seed (277 ms for 128 MiB on a loaded host): writev batches.
- checkpatch.pl is not wired into just lint (TESTING.md says it is); the fork commit lacks Signed-off-by (owner's DCO, not added by an agent); MAINTAINERS not updated.
- The supervisor ignores QEMU's 'ram-block' name and assumes the RAM file offset is the GPA (true below 0xb0000000 on q35, oracle.rs).
- Receiver plant arming confirms through receiver.log polling (1 ms), not a pipe line.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Orchestrator (wave-2 plan): bullets absorbed elsewhere. ROMs not shipped and block keying by ram-block name go to TASK-0045; dirty bits lost on a failed cut and stock migrate blinding tracking go to TASK-0046; checkpatch in lint goes to TASK-0053. The rest stays here for the hardening triage in TASK-0051.

TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority low. What is left after TASK-0045/0046/0053 took the correctness bullets: one write syscall per page and buffer_is_zero over all RAM on the seed (hold time, relevant if wave 3 measures hold on the lab), receiver plant arming by log polling, and the owner's Signed-off-by/MAINTAINERS (owner-only, see TASK-0057).
<!-- SECTION:NOTES:END -->
