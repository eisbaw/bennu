---
id: TASK-0177
title: Heartbeat scheduling class in the node unit
status: To Do
assignee: []
created_date: '2026-12-16T04:07:05Z'
labels:
  - hardening
  - mvp
dependencies: []
priority: low
ordinal: 173000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0139 (its description asked for it; not done). TASK-0110: the heartbeat threads share a process with the supervisor; under host load a starved heartbeat thread causes a false failover. Set a scheduling class for the heartbeat (CPUSchedulingPolicy/Nice in bennu-node.service, or per-thread inside the supervisor) once a measurement shows it matters on the lab hosts.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Measured on a loaded host: false-suspect rate or heartbeat gap p99 with and without the setting
<!-- AC:END -->
