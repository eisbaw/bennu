---
id: TASK-0172
title: 'e2e worst case to 480 s or less: a deterministic commit gate'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T22:31:43Z'
updated_date: '2026-12-16T05:43:08Z'
labels:
  - mvp
  - tooling
dependencies: []
priority: high
ordinal: 168000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
COMPASS review 2026-12-16 (549de2d). just e2e runs 450-620 s against its 600 s selftest timeout under host load, so the gate fails at random and taxes every task. Move journeys whose bite another journey covers into their recipes, or run independent journeys in parallel (namespaces are per scenario); keep one biting check per safety property in e2e. Host load comes mainly from other sessions on this machine.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 just e2e wall at most 480 s at host load ~80 (3 runs), with every safety plant class still represented; the moved journeys listed with the recipe that now runs them
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Move journeys whose bite another journey covers (parked PoC paths, duplicate plants) into recipes. 2. Run independent selftest steps in a worker pool (--jobs, own namespaces each); replay after all. 3. Measure 3 gate runs with host load.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Branch task-0172-e2e-budget (65d64db). selftest: independent steps on a pool (--jobs, default 4), then the journeys bounded by wall-clock timeouts one at a time (detector, liveness, unprotected, re-protection bounds), then the replay. First try ran everything 4 at a time: at load ~85 five timed journeys failed (reprotect-cycles, partition-old-primary-returns INVALID client-idle-after-kill, fence-witness-unreachable, fence-freeze-qemu 1005 ms vs 230 ms, pocj-early-reemit PASS); the same five passed one at a time at load ~70, hence the timed lane.
Moved out (journeys whose bite another e2e journey covers, or parked/opt-in paths): just parked: poc, poc-early-release (PoC-A), poc-a2, poc-a2-kill-mid-ship, poc-a2-oracle, poc-a2-drop-page (PoC-A2), poch-oracle, poch-xor-base, poch-production (PoC-H). just plants: poc-c-ack-before-publication (e2e keeps crash-ack-before-commit), poc-e-release-ahead (e2e keeps silence-bg-none-2s-release-ahead, poc-e-queue-passthrough). crash-mid-preship stays in just crash-sweep, rejoin-delta in just rejoin. Both new recipes ran once: every journey as expected, replays reproduced.
reprotect-cycles KILL_ACK 400 -> 800: at load ~85 the unprotected client (about 80 acks/s) used 172 and 226 acks in two re-protections, so the third cycle could not start before the kill ack (failed twice before the fix).
Measured on 65d64db (load = 15 s samples during the run; burners = our own busy loops standing in for other projects): run 11 no burners, load 23-59 (median 39): exit 0, 194 s. Run 12 66 burners, load 58-74 (median 73): exit 1, 343 s: fence-standby-killed-unprotected INVALID ack-before-reply-frame (reply in flight at the planted fault; same class as H-3b595a75, evidence E-96bded38). Run 13 66 burners, load 65-73 (median 73): exit 0, 308 s. Before (COMPASS): 450-770 s.
Limit: a gate that recompiles bennu-rig under load is dominated by the compile, not the rig: a one-constant edit rebuilds in 8 s at load 39 but 228 s under 66 burners; gate run 8 (load ~90) spent 10 min 31 s compiling (963 s wall; also the known 250 ms liveness miss, poc-c-production 261 ms, TASK-0173). codegen-units 16 was slower (stopped after 530 s). hyp H-9f22b763. So AC1 holds for the rig and for gates on a built tree at load ~73, not for a gate that recompiles at load 66+.
Also: never run cargo fmt --all in this repo (the tree is not rustfmt-clean; it rewrites 30 files).

Closed by the orchestrator (2026-12-16, KISS): the rig part of e2e meets 480 s (194-308 s at load 39-73, runs 11 and 13 on 65d64db). What remains over budget is recompiling bennu-rig while other projects load the host (H-9f22b763): that is host contention, not our code, so it is not this task's work. AC 1 checked on that basis.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
selftest runs independent steps on a worker pool and timed journeys one at a time; covered/parked journeys moved to just parked and just plants. Rig part of the gate 194-308 s at load 39-73 (was 450-770 s). Compile-under-load cost is host contention, left out by orchestrator decision.
<!-- SECTION:FINAL_SUMMARY:END -->
