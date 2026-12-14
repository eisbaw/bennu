---
id: TASK-0102
title: >-
  PoC-G: an eval workload whose output arrives while a batch is in flight
  (several clients or a chatty guest)
status: To Do
assignee: []
created_date: '2026-12-14T02:21:21Z'
updated_date: '2026-12-14T22:20:56Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 101000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
With the eval's one synchronous client no cut ever overlapped (TASK-0076, eval/comparison.md shaped-link section): the next request waits for the previous reply's release, and kv/writer emit nothing of their own. K>1 can only be judged with output during a batch in flight: e.g. two or more concurrent clients, or a guest stream. Then sweep K=1,2 on -1g5/-1g20.
<!-- SECTION:DESCRIPTION:END -->
