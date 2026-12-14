---
id: TASK-0101
title: >-
  Eval: shaped replication link (netem rate and delay) as an eval dimension; raw
  vs xlz4 re-run
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-14T01:44:49Z'
updated_date: '2026-12-14T01:44:58Z'
labels:
  - poc
  - wave-4
dependencies: []
ordinal: 100000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The veth rig makes bytes nearly free, so PoC-H's xlz4 showed no hold gain (TASK-0077). Make the replication link's rate and delay settable with netem (e.g. 1 Gbit with RTT 0, 5, 20 ms) as an eval-name parameter, not a framework, and re-run the default path (fused cut, PoC-J, raw pages) and xlz4 pages on 1 Gbit and 1 Gbit + 5 ms, txn and kv, about 3 seeds each. Report whether xlz4 dominates raw there.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The replication link's rate and RTT are an eval setting (netem on both ends), recorded in each run's rig log and measure file
- [ ] #2 pocj raw and pocj xlz4 on 1 Gbit and 1 Gbit + 5 ms RTT, txn and kv, 3 seeds each, in eval/comparison.md (shaped link section) via just eval-table
- [ ] #3 A dominance verdict raw vs xlz4 per link, recorded in comparison.md and the PRD
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. eval names take a link suffix (-1g, -1g5, -1g20): netem rate 1gbit and delay RTT/2 on both ends of primary-repl, replacing the seed's drawn delay; rig.log note and measure 'link'. 2. pocj path takes --pages (pocj-<w>-xlz4). 3. eval-table: link column. 4. 3 seeds x txn/kv (writer once if cheap) x raw/xlz4 x 1g/1g5. 5. comparison.md shaped-link section, verdict, PRD.
<!-- SECTION:PLAN:END -->
