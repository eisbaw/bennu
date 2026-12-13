---
id: TASK-0038
title: 'Hardening: one checker entry point (check --run only)'
status: Done
assignee: []
created_date: '2026-12-13T05:31:36Z'
updated_date: '2026-12-13T17:53:52Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 38000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From the mped-architect review of TASK-0008. remus-harness check has two forms: per-file paths (--client-log/--manifest/--rig-log/--query) and --run DIR. Every in-repo caller passes the standard names inside one directory (fixtures.rs now uses --run; fakes.rs and acceptance/README.md's example still use the path form). Dropping the path form removes EvidencePaths and the base/label split in judge(), leaving one rule for which files a run is judged by. The README change is an acceptance/-only commit. Related, not this task's to decide: an INVALID run still reports failover-latency-ns (the no-op-kill journey reports about 9 ms for a run with no failover), which means nothing; see TASK-0035 for checker semantics.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 check accepts only --run DIR; fakes.rs and acceptance/README.md use it; EvidencePaths is gone
- [ ] #2 fixtures and fakes tests pass unchanged in their expected verdicts
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0035. Checker entry point and checker semantics are one surface; 0038 itself defers to 0035.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0035: Checker entry point and checker semantics are one surface; 0038 itself defers to 0035.
<!-- SECTION:FINAL_SUMMARY:END -->
