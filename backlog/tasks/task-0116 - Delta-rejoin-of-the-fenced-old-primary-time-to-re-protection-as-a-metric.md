---
id: TASK-0116
title: Delta rejoin of the fenced old primary; time to re-protection as a metric
status: To Do
assignee: []
created_date: '2026-12-14T06:25:34Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 115000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). After a failover the fenced old primary differs from the promoted lineage only in pages it dirtied since the last acked epoch plus pages the new primary dirtied since promotion. Stop the old QEMU, keep its RAM file, overwrite that union from the new primary, start a fresh standby on it. Expected well under 1 s unprotected (QEMU start dominates) vs a full seed today; makes a false detection cheap, which permits a shorter timeout. Risk: the dirty set is read from a fenced, possibly hung QEMU; a crashed host lost it and needs a full seed; non-shared blocks (TASK-0056) and lineage checks add work.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Falsifier first: after a pocj-isolate run, diff the old primary's RAM file against the promoted generation; the differing pages must be a subset of the old dirty bitmap plus the in-flight batch, else record unsound and stop
- [ ] #2 Otherwise: time to re-protection measured vs a full seed; the rejoined standby passes the full-state oracle and a second failover
<!-- AC:END -->
