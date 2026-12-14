---
id: TASK-0127
title: >-
  Live seed: copy RAM while the guest runs, so the first cut pauses only for the
  last pass
status: To Do
assignee: []
created_date: '2026-12-14T19:26:18Z'
labels:
  - wave-5
  - perf
dependencies: []
ordinal: 125000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0115/0122: the seed cut reads all of RAM with the guest stopped, 7.4-10.4 s at 8 GiB. Every protection start (and every re-protection after a failover, TASK-0116) pays it. Standard pre-copy: ship all RAM while the guest runs with dirty tracking on, then ship what was dirtied in further passes, then take the first fused cut, which only carries the last pass. Simplest form first: one or two live passes using the existing cut machinery's dirty tracking (or stock migration's RAM iteration into the standby's file), then the normal first cut.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 8 GiB guest: pause of the first protected cut, before/after (~3 runs); total seed time and bytes recorded
- [ ] #2 Full-state oracle equal after a failover right after a live seed; a planted 'skip the final pass' is caught by the oracle, shown red then green
<!-- AC:END -->
