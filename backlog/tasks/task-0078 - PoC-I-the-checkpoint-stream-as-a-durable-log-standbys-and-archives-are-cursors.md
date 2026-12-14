---
id: TASK-0078
title: >-
  PoC-I: the checkpoint stream as a durable log; standbys and archives are
  cursors
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T20:09:12Z'
updated_date: '2026-12-14T06:51:55Z'
labels:
  - poc
  - wave-5
dependencies: []
ordinal: 78000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Generalization dial 4 (PRD milestone 6: archive followers with independent cursors and composed deltas). Today one standby applies each batch in place and the batch is gone. The other end: every sealed epoch (parent id, pages, device state) is appended to a durable log, and each consumer reads from its own position: the hot standby at the head, a delayed replica N minutes behind (protection against bad writes), an archive used for point-in-time restore. Compaction composes consecutive deltas (latest page version wins, as in squash) into checkpoints. The output commit is unchanged: replies are still released on the hot standby's ACK only. Stays RAM-only until disks are in scope.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 With only the hot-standby cursor and no retention, this reproduces today's behaviour and numbers (regression anchor)
- [x] #2 Point-in-time restore: restore generation G from the log (a base plus composed deltas) into a fresh paused QEMU; the full-state oracle matches the primary's reference copy taken at G
- [x] #3 Planted 'compaction drops a page whose last write is in a later delta' (wrong squash order) is caught by the oracle naming the guest address, shown red then green
- [x] #4 A delayed follower runs N epochs behind and can be promoted to that generation; log growth and compaction cost measured over a few minutes of the txn and RAM-writer workloads
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Receiver --archive DIR hardlinks each committed raw record (batch-E) into an archive dir after the ACK (cursor = epoch). archive.rs: pure compose (base + consecutive deltas, newest page wins; planted order flips it), restore G into a RAM file, compact to key-G. Scenarios poci-pitr / poci-pitr-wrong-squash (oracle-style, keep-ram/keep-dev references, fresh paused QEMU, promote G). Eval modifiers -log and -a<N> for hot-path cost and growth. Results in eval/comparison.md.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Deferred to wave 5 (Fable review): serves none of the four current goals; PRD milestone 6.

forward-carried from TASK-0077: xlz4 batches are deltas against the standby's RAM, so a durable log of them is not replayable from an arbitrary cursor; the standby already commits decoded (raw) records, so a log should store those or keyframes.

Implemented (branch task-0078-log). receiver --archive DIR hard-links each committed redo record (raw, decoded; never an xlz4 wire batch) into a log after its ACK; cursor = epoch. archive.rs: pure fold (base = seed or key-K, then consecutive records, newest page wins; Order::PlantedOldestWins is the plant), plan/restore/compact (key-G). poci.rs: poci-pitr / poci-pitr-wrong-squash (just poci, outside just e2e), measure_log for eval -log runs. Eval modifiers -log and -a<N> (kill-trigger bound scales 200 ms/ack).
Results (eval/comparison.md PoC-I): no measurable hot-path cost (link after ACK, ~25 us p50, <70 us p99); log grows at the raw rate, ~15 MB/s txn, ~125 MB/s writer (6.9 GB in 55 s); whole log compacts to one 22.6 MB keyframe (touched set ~5360 pages), fold 1.2 s for 1.5 GB, 8 s for 6.9 GB (debug build). poci-pitr: G=head-1 restored into a fresh paused QEMU equal to the primary's copy, head from key-G equal, device state equal modulo devstate.ignore, G promoted and answers. Plant: oracle names exactly the 15 pages the wrong order changed.
Gotchas: the rig needs QEMU_BIN, run scenarios via just recipes; the archive must share the store's file system (hard link); the writer log outgrows a 512m tmpfs in seconds, hence 16g for -log runs; scenario names also live in scenarios::NAMES (array length).
Limits: the delayed follower is a cursor restored and promoted on demand, one epoch behind, not a running process; no retention (nothing drops records); compaction runs in the rig process after the run; one long run per workload; the long writer run's 938 ms kill->next reply is unexplained (promotion 98 ms; looks like client retransmit backoff).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-I built as an option: receiver --archive hard-links each committed raw record into a log after its ACK; archive.rs folds/restores/compacts; just poci shows PITR equal (RAM, head via keyframe, device state) and the wrong-squash plant named by guest address. No measurable hot-path cost; log grows 15-125 MB/s raw, compacts to a 22.6 MB keyframe. Retention and a running delayed follower: TASK-0120. Gate: just e2e exit 0 (589 s) on the merged tree.
<!-- SECTION:FINAL_SUMMARY:END -->
