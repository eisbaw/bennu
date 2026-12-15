---
id: TASK-0170
title: Node reclaims per-incarnation directories; promotion skips the redundant redo
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:37Z'
updated_date: '2026-12-15T22:11:01Z'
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
- [x] #1 Ten role changes leave a bounded number of directories; fault -> promoted before/after
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Perf part done with TASK-0146 (fc2ec1a): a memory-commit receiver records applied and promotion logs 'activated E redo-skipped'; split-redo-ms writer 6.2-9.7 -> 0.13-0.25, kv 1.0-1.8 -> 0.17-0.27, txn 0.6-1.2 -> 0.13-0.5; kill->promoted unchanged within detection spread (62-81 vs 62-84 ms). File-commit paths (crash points, rig-driven promotion) still redo. Directory reclaim part not done.

Directory reclaim: a standby role start removes every earlier <store>/standby-* (redo records on the RAM tmpfs; nothing reads them once their receiver ended), start_qemu keeps one earlier VM dir as <vm-dir>-old (was -old, -old2, ...), and with bounded logs role_dir keeps the newest ROLE_DIRS_KEPT=8 <name>-<k> (k now counts up from the highest present, so reclaimed numbers are not reused and dirs stay in run order). Each removal is a 'reclaimed <path>' node-log line; a failure is logged, not fatal. Journey failover-cycles-5 (10 role changes) counts what is left (cycles.rs count_dirs, file dirs, fails past the bound). Before (seed 1): stores 3 vm-old 3/2 role-dirs 3 per node, red. After 3/3: stores 1 vm-old 1 role-dirs 5 per node, all rounds PASS. kill->promoted after: 61-140 ms (15 rounds); before 120-623 ms (5 rounds, one run, loaded host): reclaim is off the promotion path, so no claimed gain. Not shown by a run: the 8-role-dir retention itself (10 role changes leave 5 per node). Recipe: just reprotect runs failover-cycles-5.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Nodes reclaim per-incarnation stores and VM dirs and keep 8 role log dirs; failover-cycles-5 leaves 1 store, 1 old VM dir, 5 role dirs per node (was 3/3/3, growing).
<!-- SECTION:FINAL_SUMMARY:END -->
