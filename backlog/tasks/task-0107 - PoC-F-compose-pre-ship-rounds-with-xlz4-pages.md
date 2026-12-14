---
id: TASK-0107
title: 'PoC-F: compose pre-ship rounds with xlz4 pages'
status: To Do
assignee: []
created_date: '2026-12-14T04:26:56Z'
updated_date: '2026-12-14T22:20:58Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 106000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Pre-ship is refused with --pages xlz4/zlz4 (supervisor check_config). xlz4 needs each pre-shipped page XORed against the version the standby will hold at that moment, i.e. the shadow must advance with pre-shipped pages and the standby must decode against staged versions, not its RAM file (TASK-0098's base question). zlz4 composes without a base. Measure on the silence cells of TASK-0075 (walk/kv, B=1 and 10, -1g).
<!-- SECTION:DESCRIPTION:END -->
