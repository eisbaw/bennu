---
id: TASK-0106
title: 'PoC-F: stage pre-shipped pages off the standby''s commit path'
status: To Do
assignee: []
created_date: '2026-12-14T04:26:55Z'
updated_date: '2026-12-14T22:20:57Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 105000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0075 measured: at B=10 s with tau 50 ms about 8000 pages are staged per epoch, and folding them into the redo record at commit (merge, CRC, a 33 MB record write) takes 70-100 ms received to committed, against 35-38 ms for the batch alone; it is most of what is left of the first reply after a silence (86-164 ms). Write staged pages to a per-epoch staging file as they arrive (outside the RAM file and the committed records) and commit by writing only the tail record that names it, with redo applying both; or fold incrementally. Keep the mid-preship crash journeys green.
<!-- SECTION:DESCRIPTION:END -->
