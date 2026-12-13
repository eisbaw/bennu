---
id: TASK-0088
title: 'Design-space eval harness: every candidate x workload in one Pareto table'
status: To Do
assignee: []
created_date: '2026-12-13T22:05:03Z'
labels:
  - infra
  - wave-4
dependencies:
  - TASK-0080
ordinal: 87000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner goal (2026-12-13): implement and evaluate all PoC candidates, drop those clearly Pareto-dominated, keep developing the most promising. This needs one comparable measurement. A 'just eval' recipe runs a matrix of {candidate configuration} x {workload: idle, txn, RAM writer, realistic writer (TASK-0087)}, a few interleaved seeds each, with host load recorded. It emits one table: pause p50, reply hold p50/p99, kill -> next reply (p50, max), bytes/s, bytes per cut, guest work rate (txn/s or writer iterations/s, so a candidate that slows the guest shows it), plus a Pareto flag per workload over (hold, failover, bytes/s, guest slowdown). Candidates are supervisor/receiver/QEMU settings, so each new PoC adds a row rather than a new script. Today's rows: the PoC-C/D'/E baseline (with TASK-0080's settings on and off) and the policy variants. Raw data to hyp; the table goes to a committed eval/ directory (overwritten per run, with history in git).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just eval runs the matrix for the existing candidates and prints the table with a Pareto flag per workload; a few seeds per cell
- [ ] #2 Adding a candidate is a config entry, not a new script (shown by adding one)
- [ ] #3 Results committed under eval/ with the host load and the commit they ran on
<!-- AC:END -->
