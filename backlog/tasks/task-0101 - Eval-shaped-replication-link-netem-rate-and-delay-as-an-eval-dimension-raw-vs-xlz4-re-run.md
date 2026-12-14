---
id: TASK-0101
title: >-
  Eval: shaped replication link (netem rate and delay) as an eval dimension; raw
  vs xlz4 re-run
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T01:44:49Z'
updated_date: '2026-12-14T02:21:56Z'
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
- [x] #1 The replication link's rate and RTT are an eval setting (netem on both ends), recorded in each run's rig log and measure file
- [x] #2 pocj raw and pocj xlz4 on 1 Gbit and 1 Gbit + 5 ms RTT, txn and kv, 3 seeds each, in eval/comparison.md (shaped link section) via just eval-table
- [x] #3 A dominance verdict raw vs xlz4 per link, recorded in comparison.md and the PRD
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. eval names take a link suffix (-1g, -1g5, -1g20): netem rate 1gbit and delay RTT/2 on both ends of primary-repl, replacing the seed's drawn delay; rig.log note and measure 'link'. 2. pocj path takes --pages (pocj-<w>-xlz4). 3. eval-table: link column. 4. 3 seeds x txn/kv (writer once if cheap) x raw/xlz4 x 1g/1g5. 5. comparison.md shaped-link section, verdict, PRD.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed on branch task-0076-pocg (49b14fc code, c3dffec results), merged 3a6eedc. Eval modifiers -1g/-1g5/-1g20 (netem rate 1000mbit, delay RTT/2 on both ends of primary-repl, limit 100000 packets) replace the seed's drawn 0-2 ms delay; schedule gets repl-rate-mbit, rig.log a 'shape' note, measure a 'link' line; eval-table a link column. pocj takes -xlz4 (fence::Opts.pages). Results (eval/comparison.md, shaped-link section, 3 seeds, 0 failed): 1g5 kv hold xlz4 14.6 vs raw 17.8-19.0, txn/s 38.5 vs 31-35; 1g txn 7.5-8.3 vs 8.8-9.8; writer 1g 29.9 vs 51.7; 1g kv, 1g5 txn and 1g20 kv overlap. Verdict: xlz4 dominates raw on user-facing metrics on bandwidth-limited links, not strictly (CPU +0.5-1 ms/cut, standby decode, 128 MiB shadow). hyp H-8f49b5f6 supported 0.75. Gotchas: the older veth eval rows had a random 0-4 ms RTT (the seed's drawn delay). Heartbeats queue behind batches on a shaped FIFO (TASK-0104); journal mirror unshaped (TASK-0104).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Replication link rate and RTT are an eval modifier (netem on both ends). pocj raw vs xlz4 re-run on 1 Gbit RTT 0/5 ms (and 20 ms, writer extras), 3 seeds: xlz4 wins hold where bandwidth costs (1g5 kv 14.6 vs 17.8-19.0 ms, writer 30 vs 52 ms), overlaps elsewhere; verdict in comparison.md and the PRD.
<!-- SECTION:FINAL_SUMMARY:END -->
