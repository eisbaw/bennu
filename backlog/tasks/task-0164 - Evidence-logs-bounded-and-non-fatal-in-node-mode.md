---
id: TASK-0164
title: Evidence logs bounded and non-fatal in node mode
status: To Do
assignee: []
created_date: '2026-12-15T19:46:25Z'
labels:
  - availability
dependencies: []
priority: high
ordinal: 161000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. gate.log, supervisor.log, the QMP transcript, queue.log (50 lines/s) and receiver.log grow without bound (est. ~1 GB/day idle from queue.log alone); a full filesystem makes the next gate-log write fail, which ends the supervisor with the gate holding (the standby's receiver exits). One sink per process with a policy: rig mode complete and fatal, node mode bounded (rotation or ring) and non-fatal. Decisions never read logs: node::granted_term and Gate::attach take typed state (witness lease, x-bennu-queue reply).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Node mode: a log write error (full or read-only fs, planted) does not end the supervisor or receiver, shown red then green; log size bounded over a long run; node::granted_term gone
<!-- AC:END -->
