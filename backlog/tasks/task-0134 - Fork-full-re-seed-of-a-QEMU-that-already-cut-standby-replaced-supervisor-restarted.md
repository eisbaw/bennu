---
id: TASK-0134
title: >-
  Fork: full re-seed of a QEMU that already cut (standby replaced, supervisor
  restarted)
status: To Do
assignee: []
created_date: '2026-12-14T22:17:30Z'
updated_date: '2026-12-14T22:17:54Z'
labels:
  - mvp
  - fable-review
dependencies: []
priority: high
ordinal: 132000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-14 (code read of migration/bennu.c at fork c27ba91954b and gate_io.rs; not run). QEMU keeps session state across supervisors: bennu_tracking, bennu_blocks_shipped, the dirty bitmap, bennu_last_cut, and filter-bennu's epoch counter. A second supervisor on the same QEMU cannot protect it: x-bennu-seed-pass refuses once the first cut was taken; its first x-bennu-cut (parent 0, blocks, skip-zero) would carry only the pages dirty since the previous cut, not all of RAM; and Gate::closed_by_cut then stops it on the epoch mismatch (queue epoch N against the supervisor's 1). That last check is the only thing between a replaced standby (fresh RAM file, receiver at generation 0) and a partial RAM image committed as generation 1. Unreachable on the rig today (every run starts a fresh primary QEMU; rejoin seeds from a promoted QEMU that never cut), but standby replacement, a supervisor restart and every re-protection after the first need it. Fix: a way to start a new session on a running QEMU (e.g. x-bennu-seed-pass 'restart': mark the whole shared block dirty, clear blocks-shipped, last-cut and the pre-ship countdown), and a supervisor that starts at parent 0 uses it and adopts the queue's filling epoch (x-bennu-queue) instead of assuming 1.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Journey: primary protected for some cuts; standby QEMU, receiver and RAM file replaced by fresh ones; a new supervisor live-seeds; RAM oracle equal at the first cut and a failover after it passes the checker
- [ ] #2 Planted (the restart left out) on the same journey: the oracle names pages missing on the standby, red then green
<!-- AC:END -->
