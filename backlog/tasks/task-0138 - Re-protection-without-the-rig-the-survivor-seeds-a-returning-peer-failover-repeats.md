---
id: TASK-0138
title: >-
  Re-protection without the rig: the survivor seeds a returning peer, failover
  repeats
status: To Do
assignee: []
created_date: '2026-12-14T22:18:54Z'
updated_date: '2026-12-14T23:28:05Z'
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
<!-- SECTION:NOTES:END -->
