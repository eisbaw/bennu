---
id: TASK-0031
title: 'Hardening: clock domain of evidence timestamps'
status: To Do
assignee: []
created_date: '2026-12-13T04:00:46Z'
updated_date: '2026-12-14T22:20:45Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
priority: low
ordinal: 31000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred from the TASK-0006 deep gate. Evidence uses CLOCK_REALTIME; a step during a run skews acks-before-kill and latency and can trip time-order rules. Document the clock domain, consider CLOCK_MONOTONIC (needs a raw clock read: libc or /proc) for the local rig with 'clock monotonic' in a format bump, and keep realtime for lab runs with synchronised clocks.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority high for the lab: on two hosts the gate oracle compares switch-capture stamps with the standby's acks stamps and the checker orders client, rig and capture times across machines; CLOCK_REALTIME across hosts needs a stated sync bound (or per-host monotonic plus offsets) before any lab verdict is trusted. Related to TASK-0035 AC6.
<!-- SECTION:NOTES:END -->
