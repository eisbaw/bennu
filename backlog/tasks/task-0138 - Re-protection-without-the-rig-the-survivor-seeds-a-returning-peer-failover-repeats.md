---
id: TASK-0138
title: >-
  Re-protection without the rig: the survivor seeds a returning peer, failover
  repeats
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:18:54Z'
updated_date: '2026-12-15T19:45:28Z'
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
- [x] #1 Planted: the returning node starts as primary (ignores the lease): caught as two-emitters or refused by the witness, red then green
- [x] #2 Journey, rig injects faults only (the rig lifts the old node's fence on the witness's word, a fence-owner stand-in): failover (detector, witness, fence), old node returns and is re-protected, second failover back by the same detector and witness path, third failover again; the runs are chained, one client per round, each round judged by the checker PASS (owner's KISS decision: no checker for several kills on one connection); time unprotected per round recorded
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): MVP cut: re-protect by a full live seed only. The delta rejoin (TASK-0116) needs the old QEMU still alive, one batch in flight, no pre-ship, and its old-primary page set has never changed a result on this rig (base-added-pages 0 in every run; the plant without it was void, eval/comparison.md), so its safety net is unproven where it would matter. It saves about 0.6 s of 1.4-2.0 s at 8 GiB; the standby QEMU start dominates either way. Keep --seed-base as it is, do not wire it into the role loop until a guest whose two copies diverge shows the set is needed and complete. Read AC 1 as 'full seed'. Also: with TASK-0136 the survivor is 'sole holder' under a bumped term; the returning node learns the term from the witness, and the receiver refuses a stream of an older term (TASK-0143).

Landed (merge e75c6d5; fork dad9e740b3e): the supervisor runs one session per standby; on the sole grant it opens the gate and tries the standby's address every --reprotect-ms (default 1000, queue gate only); a receiver answering the hello of the current term (receive --term lease) gets x-bennu-restart, the seed (bound extended by size at 100 MB/s), a re-hold before the first cut at parent 0, status protected yes, 'reprotected <T> epoch <E> unprotected-ms <ms>'. Gate oracle: open->hold stretches (an open covers the filling epoch only when no hold follows). filter-bennu: switched on again, the filling epoch is no longer counted released. Journeys: reprotect-cycles (3 standby power pulls each re-seeded, then the primary killed and the 3rd standby promoted by detector+witness; checker PASS, gate PASS) 3 of 3 + e2e; kill -> re-protected 2.14-2.25 s at 128 MiB (bound 1.0 + node start 0.58-0.75 + retry phase 0.24-0.56 + seed ~0.1). reprotect-witness-return 3 of 3; reprotect-stale-hello 3 of 3. e2e exit 0 (450 s). Review (mped-architect) found an oracle leak (open covering the re-held epoch), a missing-frame false fail, --seed-base breaking later sessions, and a stopped large seed tripping the sole bound: all fixed before the gate. NOT met: AC1 as written (failover cycles: the promoted standby has no supervisor and its QEMU no filter-bennu; the old primary's node stays fenced; the checker judges one kill per run) and AC2 (returning node starting as primary). Re-protection here follows standby loss/cut-off, not failover; the standby node's restart is the rig's (node agent: TASK-0137).

Re-protection after a failover (branch task-0138-failover). Node agent: a receiver that promoted (exit 0) makes the node the primary of the term its receiver log says it was granted (no second lease read): 'supervise --start sole' on the promoted QEMU (new: no standby at start, status protected no, stdout 'unprotected <T>', waits for a standby every --reprotect-ms, the first that answers the hello of its term is seeded, 'reprotected'). The node's start checks both supervisor configs (booting and sole). Every node QEMU starts with -S: the node adds the gate (holding unless the lease names the node), then 'cont' for a primary. Journey 'failover-cycles' (cycles.rs, in just reprotect): three rounds, each its own checker run directory failover-<k>/ (the rig switches its rig log after each round's query: rig.rs switch_log, per-window guest frames; the still-cut links of the victim are said at the window start); kill primary -> detector+witness+fence promote -> sole supervisor -> client ends -> query -> the rig lifts the fence once the lease names the other node, powers the old node on from its own config -> it comes up standby -> reprotected (term checked against the lease, status protected yes); after round 3 the old node returns too (last-return/, no checker: checked no running standby, no second emitter). The returning node's QEMU is polled until its receiver listens in every run (not only the plant); each round's promoted node must also hold every earlier round's acked IDs. Results, seeds 1-3: 9/9 rounds checker PASS, kill->next reply 212-220 ms, kill->promoted 69-95 ms, node back->listening 0.60-0.66 s, listening->reprotected 0.81-1.19 s, promoted->reprotected 2.18-2.26 s, new primary unprotected 2.17-2.23 s (eval/comparison.md 'Re-protection after a failover'). AC2: failover-cycles-ignore-lease: the returning node starts as primary against the lease (first role only); its QEMU is seen running before round 2's kill: round 2 checker FAIL promoted-before-kill, 3/3; green (no plant) PASS. Also shown in that run: its gate holding, its supervisor refused by the lease (exit 4), the node back as standby and re-protected. Found by the plant: a supervisor refused before opening its log left gate.log behind; the node's later primary role picked the same dir, failed on create_new and killed the just-promoted QEMU: role_dir now wants a dir with none of the role's files. Architecture review (mped-architect, read-only) before the gate: blocker B1 (the plant was caught by a plant-only poll) fixed by watching every returning node; S1 (lease re-read after promotion could kill the promoted guest) fixed (term from the receiver log); S2 sole config checked at start; S3 still-cut links said at each window start; S4 last return checked, durability across rounds; S5 one observed promotion per window, query of the node that really promoted; S6 reprotected term == lease term; S7 -S + gate + cont; L1 reap the role process; L3 stop_tree tolerates a group gone. Not done: N1 (a lease-holding primary node restarted boots an empty guest under its unchanged term: TASK-0139's restart semantics); N2 the fence is lifted by the rig (fence owner stand-in), the system's own path out of a fence is untested; N3 status says standby for the ms between promotion and the sole supervisor's first write. AC1 deviation: one client connection per round, not one throughout (the checker judges one kill per run; the owner allowed chaining the runs). TASK-0157/0158 were not needed. Merge c58eafb; gate just e2e exit 0 (403 s). AC1 left unchecked only for 'one client connection throughout' (a client per round, each round its own checker run); everything else in it holds: rig injects faults only, detector+witness+fence failovers x3, old node re-protected each time, every verdict PASS, time unprotected per round recorded. Change the AC to the chained form or ask for a checker that judges several kills in one run (one connection) if that is wanted.

AC reworded (owner's KISS decision): chained runs, one client per round, each judged by the checker. Met: failover-cycles 9/9 rounds checker PASS on master c360bd3 (3 runs, load ~11) and again 9/9 on master after TASK-0157/0158/0159 and 9/9 with TASK-0161 (load 53-108); time unprotected per round recorded in failover-cycles. The rig lifts the old node's fence (fence-owner stand-in, N2 still open).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Re-protection after a failover by the nodes: three chained failovers, each old node re-protected, every round checker PASS; returning-node-as-primary plant caught.
<!-- SECTION:FINAL_SUMMARY:END -->
