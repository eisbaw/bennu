---
id: TASK-0055
title: 'Failed cut: recovery beyond one in-window retry'
status: To Do
assignee: []
created_date: '2026-12-13T13:47:57Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
ordinal: 55000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0046 recovers a failed x-remus-cut by retrying once with the guest still stopped; a second failure ends the supervisor. A persistent cause (ENOSPC on the cut file, a migration racing the cut) therefore stops protection rather than holding output while the guest runs. Options: cont and re-cut with the gate epoch kept closed (needs an epoch queue that can merge E into E+1; sch_plug cannot, PoC-E's queue could), or bounded retries with backoff while stopped. Measure the doubled pause of a retried cut.
<!-- SECTION:DESCRIPTION:END -->
