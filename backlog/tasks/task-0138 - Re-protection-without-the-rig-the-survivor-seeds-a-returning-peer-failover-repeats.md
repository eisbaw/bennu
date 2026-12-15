---
id: TASK-0138
title: >-
  Re-protection without the rig: the survivor seeds a returning peer, failover
  repeats
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-14T22:18:54Z'
updated_date: '2026-12-15T05:36:33Z'
labels:
  - mvp
dependencies:
  - TASK-0134
  - TASK-0136
  - TASK-0137
priority: high
ordinal: 136000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0116 showed the delta rejoin, but rejoin.rs is rig code: it stops and kills the old QEMU, lifts the fence, starts the standby and the supervisor, and promotes the second failover itself (no detector, witness or journal; judged outside the checker). For a deployment the nodes must do this alone. Role loop in the node (after the node entry point exists): a promoted or sole-holder node listens for a peer; a node that starts (or was fenced and is told so) and finds the lease held by its peer comes up as standby: with its old QEMU still there it hands over its dirty set (x-bennu-dirty) for a delta seed, else a full live seed; the holder's supervisor seeds it (TASK-0134 for a QEMU that already cut) and protection resumes under the current term. The fence on the returning node's links is lifted by whoever owns the fence, on the witness's word, never by the node itself. Depends on TASK-0134, the node entry point and the sole-holder mode.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Journey, rig injects faults only: failover (detector, witness, fence), old node returns and is re-protected, second failover back by the same detector and witness path, third failover again; one client connection throughout, every verdict by the checker PASS, time unprotected per round recorded
- [ ] #2 Planted: the returning node starts as primary (ignores the lease): caught as two-emitters or refused by the witness, red then green
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): MVP cut: re-protect by a full live seed only. The delta rejoin (TASK-0116) needs the old QEMU still alive, one batch in flight, no pre-ship, and its old-primary page set has never changed a result on this rig (base-added-pages 0 in every run; the plant without it was void, eval/comparison.md), so its safety net is unproven where it would matter. It saves about 0.6 s of 1.4-2.0 s at 8 GiB; the standby QEMU start dominates either way. Keep --seed-base as it is, do not wire it into the role loop until a guest whose two copies diverge shows the set is needed and complete. Read AC 1 as 'full seed'. Also: with TASK-0136 the survivor is 'sole holder' under a bumped term; the returning node learns the term from the witness, and the receiver refuses a stream of an older term (TASK-0143).

Landed (merge e75c6d5; fork dad9e740b3e): the supervisor runs one session per standby; on the sole grant it opens the gate and tries the standby's address every --reprotect-ms (default 1000, queue gate only); a receiver answering the hello of the current term (receive --term lease) gets x-bennu-restart, the seed (bound extended by size at 100 MB/s), a re-hold before the first cut at parent 0, status protected yes, 'reprotected <T> epoch <E> unprotected-ms <ms>'. Gate oracle: open->hold stretches (an open covers the filling epoch only when no hold follows). filter-bennu: switched on again, the filling epoch is no longer counted released. Journeys: reprotect-cycles (3 standby power pulls each re-seeded, then the primary killed and the 3rd standby promoted by detector+witness; checker PASS, gate PASS) 3 of 3 + e2e; kill -> re-protected 2.14-2.25 s at 128 MiB (bound 1.0 + node start 0.58-0.75 + retry phase 0.24-0.56 + seed ~0.1). reprotect-witness-return 3 of 3; reprotect-stale-hello 3 of 3. e2e exit 0 (450 s). Review (mped-architect) found an oracle leak (open covering the re-held epoch), a missing-frame false fail, --seed-base breaking later sessions, and a stopped large seed tripping the sole bound: all fixed before the gate. NOT met: AC1 as written (failover cycles: the promoted standby has no supervisor and its QEMU no filter-bennu; the old primary's node stays fenced; the checker judges one kill per run) and AC2 (returning node starting as primary). Re-protection here follows standby loss/cut-off, not failover; the standby node's restart is the rig's (node agent: TASK-0137).
<!-- SECTION:NOTES:END -->
