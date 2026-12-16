---
id: TASK-0184
title: >-
  Guest throughput under protection: CPU+memory benchmark, unprotected vs
  protected
status: Done
assignee: []
created_date: '2026-12-16T12:30:03Z'
updated_date: '2026-12-16T13:44:12Z'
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
- [x] #1 Guest has bennu_bench=cpu|mem:MiB reporting work, unit-tested parse
- [x] #2 Unprotected baseline and protected eval cells measured on host clock, about 3 runs per cell, load noted
- [x] #3 Row in eval/comparison.md and README Numbers at v0.1
- [x] #4 Biggest cost named; cheap fix with before/after and a test that fails without it, or why not
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Bench: bennu_bench=cpu|mem:MIB in the guest; host-clock work.log; bench-*, measure-<bg|periodic>-<w>, eval-*-<w>; just bench-table. Fix: fork 7b8d59d53a copies cuts >= 16 MiB from four threads through a mapped cut file (copy-us 2.1-3.5x lower at 512 MiB); poc-c-oracle checks copy-threads. Remaining memory-bound loss inferred to be dirty-logging faults (hyp H-ff1e68a8, untested). Numbers: eval/comparison.md, README.
<!-- SECTION:NOTES:END -->
