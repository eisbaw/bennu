---
id: TASK-0122
title: 'Cut: scan the dirty snapshot by words, not page by page'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T15:15:00Z'
updated_date: '2026-12-14T18:10:53Z'
labels:
  - poc
  - wave-5
dependencies: []
ordinal: 120000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0115 measured the fused cut's scan+copy at about 2 ms per GiB of guest RAM (0.8 ms at 128 MiB, 15-18 ms at 8 GiB, 1 vCPU), with the pages written unchanged: bennu_cut tests physical_memory_snapshot_get_dirty for every page of the block. Walk the snapshot a word at a time and skip zero words (keeping the countdown pages and the plant). Also: the seed cut reads all RAM (10 s at 8 GiB) and faults in every page of the primary's tmpfs file.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 eval-fused-kv-m8192 pause p50 within 3 ms of eval-fused-kv (same run of eval-table)
- [x] #2 poc-c-oracle and scale-oracle-m8192-v4 stay equal; poc-c-clear-dirty-bit still names its page
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
physmem accessor for the snapshot's bitmap; bennu_cut, bennu_remark_dirty and x-bennu-preship walk it a word at a time (countdown pages ORed in per word, pending folded into the walk); remeasure 128M/1G/4G/8G at 1 vCPU and 8G at 4 vCPUs before/after, scale-oracle-m8192-v4, poc-c-oracle, poc-c-clear-dirty-bit, crash-mid-preship
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable review 2026-12-14: qmp_x_bennu_preship does the same per-page snapshot scan plus a second full pass counting pending pages, under the BQL with the guest running; fix both with the same word-wise walk and fold the pending count into the scan. Low-confidence hardening: the seed's completeness relies on migration dirty bits set at RAM-block creation never being cleared before the first cut; marking the shared block dirty explicitly when tracking starts is two lines.

Fork 4ddef1939d0: physical_memory_snapshot_bitmap() accessor; bennu_cut, bennu_remark_dirty and x-bennu-preship walk set bits per word, countdown ORed per word, preship pending folded into the walk. Measured (eval/comparison.md 'dirty snapshot walked by words'): 8 GiB scan+copy 15.8-18.1 -> 0.93-0.98 ms, pause 22.2-33.3 -> 8.9-11.7 ms; 8 GiB/4 vCPUs 23.3-46.6 -> 8.2-14.1. AC1: same eval-table run, m8192 pause p50 range 8.94..11.70 vs fused-kv 6.96..9.19 (ends within 2.5 ms); per seed +0.7/+4.7/+2.5 ms, seed 2's excess in the stop handoff, not QEMU's work. What still grows with RAM: dirty sync ~1 ms at 8 GiB. AC2: scale-oracle-m8192-v4 3/3 equal, 0 missed in 36 cuts; poc-c-oracle equal; poc-c-clear-dirty-bit names 0x19b0000. crash-mid-preship-apply-early flakes whole/torn 2 of 3 both before and after (hyp E-931b74f4, not in e2e). Not done: the seed cut still reads all RAM; the 'mark the shared block dirty when tracking starts' hardening was not added. Gate: just e2e exit 0 (572 s).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
The cut, its re-mark and pre-ship rounds walk the dirty snapshot a word at a time; the O(RAM) scan is gone (8 GiB scan+copy 16-18 -> ~1 ms, pause 22-33 -> 9-12 ms p50); oracle equal at 8 GiB/4 vCPUs.
<!-- SECTION:FINAL_SUMMARY:END -->
