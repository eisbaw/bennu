---
id: TASK-0032
title: 'Hardening: rig capture artifacts and pure summariser'
status: To Do
assignee: []
created_date: '2026-12-13T04:00:46Z'
labels:
  - hardening
  - wave-1
dependencies: []
ordinal: 32000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred from the TASK-0006 deep gate. (1) Keep the pcaps in the run's artifact directory so a capture summary can be re-derived and audited. (2) Make the capture summariser (first-reply-after-kill, emitted-after-kill from Seen frames) a pure function with unit tests over synthetic frames, including a primary that leaks after the kill (TASK-0028 AC2 was shown by a manual experiment, not a test).
<!-- SECTION:DESCRIPTION:END -->
