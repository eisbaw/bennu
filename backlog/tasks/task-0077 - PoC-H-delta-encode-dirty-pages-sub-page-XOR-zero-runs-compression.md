---
id: TASK-0077
title: 'PoC-H: delta-encode dirty pages (sub-page XOR, zero runs, compression)'
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-13T20:09:10Z'
updated_date: '2026-12-14T00:56:00Z'
labels:
  - poc
  - wave-4
dependencies:
  - TASK-0087
ordinal: 77000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Generalization dial 3. Today each dirty page ships whole (4 KiB). The other end of the dial: XOR each dirty page against the last version shipped, elide zero runs, compress. This is the only dial that shrinks a busy guest's hot set, which ships whole at every cut regardless of streaming (tau model, 2026-12-13: a ~4.5 MB burst per 25 ms cut). It pays off only if each write changes few bytes per page, so measure that first. The sender keeps the last shipped version of each page (the cross-check shadow already holds it). The standby keeps its RAM file as the base and applies XOR deltas in order. QEMU's XBZRLE is prior art for the encoding.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Step 1, a measurement before any encoder: per cut, a histogram of bytes changed within each dirty page on the txn, RAM-writer and idle workloads; hyp records the expected ratio and falsify-if first
- [ ] #2 The encoding is a setting; 'raw pages' reproduces today's bytes per cut exactly (regression anchor)
- [ ] #3 Planted 'XOR against the wrong base version' is caught by the full-state oracle naming the guest address, shown red then green
- [ ] #4 Bytes per cut, pause (encode CPU time inside or outside the pause), and standby apply time measured per encoding; recommendation recorded
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. hyp: expected ratios + falsify-if, before any encoder. 2. Branch task-0077-poch. 3. New pure crate bennu-pagecodec (lz4_flex, opt-level 3 in dev): per-page encode/decode for raw, zlz4 (zero-page marker + lz4), xlz4 (XOR against base + zero marker + lz4). 4. Supervisor: --pages raw|zlz4|xlz4, encode after cont against a full shadow (the cross-check shadow, now kept also for xlz4); per-cut changed-bytes measurement, encode time and supervisor CPU time in supervisor.log. 5. Receiver: decode against its RAM file before commit, commit raw (redo stays idempotent); decode/apply times in receiver.log. 6. Plant xor-base + oracle scenarios poch-oracle/poch-xor-base (acceptance commit first), red then green. 7. eval candidates zlz4/xlz4; eval-table columns KB/cut, CPU/cut, decode, apply; 3 seeds x txn/kv/writer; comparison.md; recommendation. 8. merge --no-ff, nix develop -c just e2e, push.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
From the Fable review: the RAM writer rewrites whole pages while changing almost no bytes, so it would flatter XOR delta about 1000x. Build a realistic writer workload first. Try zero-page markers and lz4 before XOR; XOR only against a bounded hot-page cache.

forward-carried from TASK-0087: realistic writer is bennu_kv (poc::KV; eval-*-kv runs; just guest-profile). Per changed page it changes mean 136 B, p50 57, p90 233; ~46% of its changed pages have 65..512 changed bytes, ~40% have <=8 (index and kernel pages). The RAM writer changes 1 byte per page and so flatters a delta encoding; judge TASK-0077 on kv. Bytes/s shipped today (eval/comparison.md): fused kv 24-26 MB/s.

Orchestrator 2026-12-14: pulled back to wave 4 after the kv profile (TASK-0087): ~136 B changed per 4 KiB dirty page (mean), so delta encoding looks promising on a realistic workload, not only on the RAM writer. Order: zero-page/lz4 first, then XOR against the last shipped version.
<!-- SECTION:NOTES:END -->
