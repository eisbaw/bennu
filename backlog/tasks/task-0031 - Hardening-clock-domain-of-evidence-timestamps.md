---
id: TASK-0031
title: 'Hardening: clock domain of evidence timestamps'
status: To Do
assignee: []
created_date: '2026-12-13T04:00:46Z'
updated_date: '2026-12-13T08:14:46Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 31000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred from the TASK-0006 deep gate. Evidence uses CLOCK_REALTIME; a step during a run skews acks-before-kill and latency and can trip time-order rules. Document the clock domain, consider CLOCK_MONOTONIC (needs a raw clock read: libc or /proc) for the local rig with 'clock monotonic' in a format bump, and keep realtime for lab runs with synchronised clocks.
<!-- SECTION:DESCRIPTION:END -->
