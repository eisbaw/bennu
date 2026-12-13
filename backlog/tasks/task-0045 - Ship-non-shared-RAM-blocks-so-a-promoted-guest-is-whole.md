---
id: TASK-0045
title: Ship non-shared RAM blocks so a promoted guest is whole
status: To Do
assignee: []
created_date: '2026-12-13T12:34:57Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 45000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD Direction after wave 1, gap 1. x-remus-cut skips non-shared RAM blocks (BIOS and option ROMs), and the paused standby frees its ROM data at startup without refilling it, so a promoted guest that reboots finds no BIOS. Ship each non-shared block at least once, in the first batch and again whenever it changes, and have the oracle compare those blocks too. Also add checkpatch.pl on the fork patch to just lint, as TESTING.md requires (TASK-0043).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A promoted guest reboots after failover and serves transactions again (journey step)
- [ ] #2 The oracle compares non-shared blocks; a planted ROM byte left out of the stream is reported by block name and offset
- [ ] #3 just lint runs checkpatch.pl on the fork commits and fails on a planted style error
<!-- AC:END -->
