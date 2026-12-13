---
id: TASK-0087
title: Realistic writer workload for the guest (instrument)
status: To Do
assignee: []
created_date: '2026-12-13T21:53:24Z'
labels:
  - infra
  - wave-4
dependencies: []
ordinal: 87000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
COMPASS: TASK-0077 (delta encoding) and TASK-0075 (pre-ship) are flattered by the RAM writer, which rewrites whole pages while changing almost no bytes. Add a guest workload closer to a real service, e.g. a small key-value store or a log-structured writer with skewed key popularity. Record its dirty rate, hot-set size and bytes changed per dirty page. Keep it simple; one workload is enough.
<!-- SECTION:DESCRIPTION:END -->
