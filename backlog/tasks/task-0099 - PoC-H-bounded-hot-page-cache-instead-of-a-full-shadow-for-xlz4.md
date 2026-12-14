---
id: TASK-0099
title: 'PoC-H: bounded hot-page cache instead of a full shadow for xlz4'
status: To Do
assignee: []
created_date: '2026-12-14T01:22:31Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 98000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
xlz4 keeps a full copy of guest RAM on the primary (128 MiB here) as the XOR base. A bounded cache of the last shipped version of hot pages (raw or zlz4 for a miss) would cap that memory; measure the hit rate on kv first. From TASK-0077.
<!-- SECTION:DESCRIPTION:END -->
