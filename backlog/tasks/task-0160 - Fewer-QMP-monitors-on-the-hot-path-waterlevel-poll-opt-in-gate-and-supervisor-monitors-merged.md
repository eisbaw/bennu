---
id: TASK-0160
title: >-
  Fewer QMP monitors on the hot path: waterlevel poll opt-in, gate and
  supervisor monitors merged
status: To Do
assignee: []
created_date: '2026-12-15T06:45:15Z'
labels:
  - perf
dependencies: []
priority: medium
ordinal: 157000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. QEMU runs five QMP monitors; waterlevel polls x-bennu-queue every 20 ms on the shipping path, and every cut sends STOP and RESUME events to all five. Make waterlevel opt-in (eval only) and merge the gate and supervisor monitors. Est. 0.2-0.5 ms of pause.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Pause p50 and the stop-notifiers column of poc-report before/after on fused-kv and pocj-kv (~3 runs)
<!-- AC:END -->
