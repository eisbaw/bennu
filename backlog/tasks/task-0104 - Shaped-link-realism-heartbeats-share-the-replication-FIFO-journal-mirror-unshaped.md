---
id: TASK-0104
title: >-
  Shaped link realism: heartbeats share the replication FIFO; journal mirror
  unshaped
status: To Do
assignee: []
created_date: '2026-12-14T02:21:26Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 103000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0101. Heartbeats ride the replication link, so on a rate-limited FIFO they queue behind a batch (writer: 4.5 MB is 36 ms at 1 Gbit against a 50 ms detection timeout); three writer runs did not false-promote. A real deployment needs a priority queue or its own path for heartbeats; measure the false-promotion margin. The PoC-J journal mirror runs on its own unshaped link on the rig, so client frames do not pay the shaped link's cost.
<!-- SECTION:DESCRIPTION:END -->
