---
id: TASK-0103
title: 'PoC-G pipelined path: coverage and latency gaps'
status: To Do
assignee: []
created_date: '2026-12-14T02:21:24Z'
updated_date: '2026-12-14T22:20:57Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 102000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0076. (1) --inflight >1 refuses crash points, --epochs/--reference oracle runs, cross-check and every plant but release-next: no crash point covers a kill with two committed-but-unapplied or one committed plus one staging batch; no full-state oracle run with K=2. (2) The main thread polls the ack channel every 1 ms while waiting for a cut (up to 1 ms of hold); an event-driven wait on both the QMP event socket and the ack fd removes it. (3) A batch larger than the socket send buffer blocks the main thread in write, delaying releases of earlier acks; a sender thread or a larger SO_SNDBUF. (4) The journal replay bound from the K-th ancestor's ack is unit-tested only; no PoC-J run promoted with an overlap at the kill. (5) sup CPU per cut for K>1 stops at the send, without the release.
<!-- SECTION:DESCRIPTION:END -->
