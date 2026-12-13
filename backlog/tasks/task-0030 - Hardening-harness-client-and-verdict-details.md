---
id: TASK-0030
title: 'Hardening: harness client and verdict details'
status: To Do
assignee: []
created_date: '2026-12-13T04:00:45Z'
updated_date: '2026-12-13T08:14:45Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 30000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred from the TASK-0006 deep gate. (1) Client reply timeout is a socket read timeout per read() call, so a peer trickling bytes can stretch one reply well past --reply-timeout-ms; enforce a per-reply deadline. (2) Store::pop_last exists only for test fakes; move the planted-loss hook out of the production API. (3) The 'acks-none mode' raised in the deep-gate review: define and test it (see the TASK-0006 review notes; scope not confirmed by the implementer). (4) Put the run nonce in the verdict output so a verdict file names its run. (5) INVALID masks FAIL reasons by design; record the masked FAIL reasons (e.g. as informational lines) so a run that is both invalid and broken is visible.
<!-- SECTION:DESCRIPTION:END -->
