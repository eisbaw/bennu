---
id: TASK-0006
title: 'Acceptance harness: transaction client and survival checker'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0005
ordinal: 6000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TESTING.md acceptance signal. A client holding one TCP connection issues numbered transactions and logs each acknowledged ID and timestamps; a checker compares acknowledged IDs with IDs found in the surviving system and reports failure-to-next-reply latency. Proven against a fake server (no QEMU) that can be told to lose the last acknowledged transaction.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Checker passes against an honest fake server and fails, naming the missing ID, against the lossy fake
- [ ] #2 Client distinguishes reconnect on a new connection from resumption of the same connection
- [ ] #3 Lossy-fake fixture runs as part of just e2e
<!-- AC:END -->
