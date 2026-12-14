---
id: TASK-0122
title: 'Cut: scan the dirty snapshot by words, not page by page'
status: To Do
assignee: []
created_date: '2026-12-14T15:15:00Z'
labels:
  - poc
  - wave-5
dependencies: []
ordinal: 120000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0115 measured the fused cut's scan+copy at about 2 ms per GiB of guest RAM (0.8 ms at 128 MiB, 15-18 ms at 8 GiB, 1 vCPU), with the pages written unchanged: bennu_cut tests physical_memory_snapshot_get_dirty for every page of the block. Walk the snapshot a word at a time and skip zero words (keeping the countdown pages and the plant). Also: the seed cut reads all RAM (10 s at 8 GiB) and faults in every page of the primary's tmpfs file.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 eval-fused-kv-m8192 pause p50 within 3 ms of eval-fused-kv (same run of eval-table)
- [ ] #2 poc-c-oracle and scale-oracle-m8192-v4 stay equal; poc-c-clear-dirty-bit still names its page
<!-- AC:END -->
