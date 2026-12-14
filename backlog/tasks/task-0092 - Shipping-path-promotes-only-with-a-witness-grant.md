---
id: TASK-0092
title: Shipping path promotes only with a witness grant
status: Done
assignee: []
created_date: '2026-12-13T23:53:04Z'
updated_date: '2026-12-14T06:09:37Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 91000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. poc-c-production and poc-detect still promote on detection alone (receiver without --witness); only the fence-* journeys use the witness. Make --witness mandatory with --heartbeat on the shipping path. Blocker: in a kill run the witness's fence of the already-dead primary logs 'fence primary' next to 'kill primary', which the checker's one-authority-change rule refuses; decide whether the agent logs a note for a dead node or the checker allows kill plus fence.
<!-- SECTION:DESCRIPTION:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Done in TASK-0109: receive --heartbeat requires --witness; every detection journey and eval cell starts the witness and fence agent; in a kill run the fence of the already killed primary is logged as 'note fence-after-kill' (the kill stays the one authority change, FORMATS.md).
<!-- SECTION:FINAL_SUMMARY:END -->
