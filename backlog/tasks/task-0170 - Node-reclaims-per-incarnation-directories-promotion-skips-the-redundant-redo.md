---
id: TASK-0170
title: Node reclaims per-incarnation directories; promotion skips the redundant redo
status: To Do
assignee: []
created_date: '2026-12-15T19:46:37Z'
labels:
  - perf
dependencies: []
priority: low
ordinal: 167000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. node::fresh_store/role_dir/start_qemu leave standby-<k> on the RAM tmpfs and <vm-dir>-old<n> at every role change (a flapping standby leaks tmpfs). promote::prepare_resident re-reads, re-CRCs and rewrites the newest record although the apply already finished (1-4 ms of failover): record the applied epoch and skip.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Ten role changes leave a bounded number of directories; fault -> promoted before/after
<!-- AC:END -->
