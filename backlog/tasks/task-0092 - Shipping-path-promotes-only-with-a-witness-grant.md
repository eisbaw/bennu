---
id: TASK-0092
title: Shipping path promotes only with a witness grant
status: To Do
assignee: []
created_date: '2026-12-13T23:53:04Z'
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
