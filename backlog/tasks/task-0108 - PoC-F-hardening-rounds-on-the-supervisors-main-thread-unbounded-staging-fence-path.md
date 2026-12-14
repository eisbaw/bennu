---
id: TASK-0108
title: >-
  PoC-F hardening: rounds on the supervisor's main thread, unbounded staging,
  fence path
status: To Do
assignee: []
created_date: '2026-12-14T04:26:58Z'
updated_date: '2026-12-14T22:20:58Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 107000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0075: (1) a pre-ship round runs on the supervisor's main thread (QMP 2-5 ms plus the send of the due pages, up to MBs at 1 Gbit), so output arriving meanwhile waits; send in a thread or cap bytes per round (the Fable 'dirty-byte budget'). (2) The standby's staging is unbounded in memory (32 MB seen at B=10 walk). (3) Pre-ship is not wired into the PoC-J fence path (fence.rs Opts) nor periodic policy. (4) Below the cliff, pre-ship fills a shaped FIFO and heartbeats queue behind it (see TASK-0104).
<!-- SECTION:DESCRIPTION:END -->
