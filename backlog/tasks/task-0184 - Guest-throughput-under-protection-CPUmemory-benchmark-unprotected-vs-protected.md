---
id: TASK-0184
title: >-
  Guest throughput under protection: CPU+memory benchmark, unprotected vs
  protected
status: In Progress
assignee: []
created_date: '2026-12-16T12:30:03Z'
labels: []
dependencies: []
ordinal: 180000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
README says guest throughput on a CPU- and memory-heavy benchmark is not yet measured. Add a guest benchmark (pure-CPU loop; memory writer over a 64 MiB / 512 MiB / 2 GiB working set), run unprotected vs protected (default output-bg, forced periodic), report slowdown, cut pause, pages/batch, replication bandwidth; look at the biggest cost for a cheap fix.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Guest has bennu_bench=cpu|mem:MiB reporting work, unit-tested parse
- [ ] #2 Unprotected baseline and protected eval cells measured on host clock, about 3 runs per cell, load noted
- [ ] #3 Row in eval/comparison.md and README Numbers at v0.1
- [ ] #4 Biggest cost named; cheap fix with before/after and a test that fails without it, or why not
<!-- AC:END -->
