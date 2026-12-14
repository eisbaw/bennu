---
id: TASK-0078
title: >-
  PoC-I: the checkpoint stream as a durable log; standbys and archives are
  cursors
status: To Do
assignee: []
created_date: '2026-12-13T20:09:12Z'
updated_date: '2026-12-14T01:29:01Z'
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
- [ ] #1 With only the hot-standby cursor and no retention, this reproduces today's behaviour and numbers (regression anchor)
- [ ] #2 Point-in-time restore: restore generation G from the log (a base plus composed deltas) into a fresh paused QEMU; the full-state oracle matches the primary's reference copy taken at G
- [ ] #3 Planted 'compaction drops a page whose last write is in a later delta' (wrong squash order) is caught by the oracle naming the guest address, shown red then green
- [ ] #4 A delayed follower runs N epochs behind and can be promoted to that generation; log growth and compaction cost measured over a few minutes of the txn and RAM-writer workloads
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Deferred to wave 5 (Fable review): serves none of the four current goals; PRD milestone 6.

forward-carried from TASK-0077: xlz4 batches are deltas against the standby's RAM, so a durable log of them is not replayable from an arbitrary cursor; the standby already commits decoded (raw) records, so a log should store those or keyframes.
<!-- SECTION:NOTES:END -->
