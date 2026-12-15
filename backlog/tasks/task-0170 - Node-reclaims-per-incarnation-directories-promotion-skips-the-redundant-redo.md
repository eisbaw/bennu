---
id: TASK-0170
title: Node reclaims per-incarnation directories; promotion skips the redundant redo
status: To Do
assignee: []
created_date: '2026-12-15T19:46:37Z'
updated_date: '2026-12-15T20:34:16Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Perf part done with TASK-0146 (fc2ec1a): a memory-commit receiver records applied and promotion logs 'activated E redo-skipped'; split-redo-ms writer 6.2-9.7 -> 0.13-0.25, kv 1.0-1.8 -> 0.17-0.27, txn 0.6-1.2 -> 0.13-0.5; kill->promoted unchanged within detection spread (62-81 vs 62-84 ms). File-commit paths (crash points, rig-driven promotion) still redo. Directory reclaim part not done.
<!-- SECTION:NOTES:END -->
