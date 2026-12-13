---
id: TASK-0051
title: >-
  Hardening wave 2: triage and work the parked hardening tasks against the
  stabilized PoC surfaces
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:34:59Z'
updated_date: '2026-12-13T17:54:46Z'
labels:
  - hardening
  - wave-2
dependencies:
  - TASK-0048
ordinal: 51000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Consolidated hardening block against the surfaces wave 2 stabilized (not PoC-E, which is hardened in wave 3). Triage the parked hardening tasks and TASK-0014: close the obsolete ones, merge duplicates, and work the rest under the DEEP gate.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Every task labelled hardening and parked, plus TASK-0014, has a recorded disposition: obsolete with a reason, merged, or done with a commit
- [x] #2 Each worked fix that changes behaviour has a check shown red first; the DEEP review gate ran
- [x] #3 Rig wall time is recorded in run artifacts and stays inside the e2e budget
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Triage only (owner steer): read every parked/deferred hardening task plus TASK-0014 against the code, PRD and done tasks; record obsolete / merged / carry-to-wave-3 on each; close obsolete and merged ones; fix nothing unless a wave-3 PoC would trip over a correctness bug; answer AC3 from the latest e2e artifacts.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Orchestrator 2026-12-13, owner steer (rapid R&D: no hardening, lint does not matter): scope this to TRIAGE ONLY. Record a disposition for every parked hardening task: obsolete (with the reason), merged into another, or carried into wave 3 with a one-line reason why it matters to the next PoC. Fix nothing unless it is a real correctness bug that a wave-3 PoC would trip over; any such fix gets a red-first check. AC2's DEEP gate applies only to fixes actually made.

Triage done (no code changed). Scope: every hardening task labelled parked plus the unlabelled-parked hardening TASK-0037, 0039, 0041, plus TASK-0014; TASK-0061 is a wave-3 PoC, not in scope.
- Obsolete, closed: TASK-0014 (oracle scope done by TASK-0047/0045), TASK-0039 (gate moved into QEMU, netem only on primary-repl), TASK-0041 (PoC-A superseded by the fork cut and PoC-E).
- Merged, closed with their content appended to the target: 0025->0026, 0033->0027, 0032->0036, 0040->0036, 0038->0035, 0030->0035, 0029->0034, 0044->0064 (netlink-gate bullets obsolete with PoC-E), 0058->0059.
- Carried to wave 3, each with a priority and reason in its notes: 0026, 0027, 0031, 0034, 0035, 0036, 0037 (AC1, AC2 found met and ticked), 0042, 0043, 0055, 0056, 0057, 0059, 0060, 0062, 0063, 0064.
- Highest for wave 3: TASK-0026 AC3 (fork exists only in this checkout's qemu/.git), TASK-0035 AC1/AC6 (promotion decided by project code; lab tolerance), TASK-0031 (cross-host clock domain), TASK-0060 (standby-side kills), TASK-0055 (decide epoch merge while TASK-0061 has the queue open).
- No fix: nothing found is a correctness bug a wave-3 PoC would trip over; the nearest (receiver allocates from unchecked header lengths, TASK-0042) needs a bad or hostile sender, which the rig does not have.
- AC2: no behaviour-changing fix was made, so there is no red-first check and no DEEP gate to run; ticked as vacuously met per the orchestrator note.
- AC3, from the e2e artifacts, not from a fresh run: the gate run for 3c9ae30 (target/e2e/20261213T184222-563695) started 18:42:22 (directory name) and its last artifact is 18:48:30, about 6 min 8 s; the run before (20261213T175853-4039939) took about 4 min 53 s. Budget 10 min, enforced by timeout in the e2e recipe. Limitation: wall time is recorded only implicitly (start stamp in the directory name, end by file mtime); selftest prints per-step seconds to stderr, which is not kept in the run directory. Writing the total into the run directory is a one-liner if wanted.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Triage only (owner steer). Every parked hardening task plus TASK-0014 has a disposition: 3 obsolete (closed), 9 merged (closed, content appended to the target), 17 carried to wave 3 with a priority and reason. No fixes made. Rig wall time about 6 min against the 10 min budget, read from the latest e2e artifacts (implicit: dir-name start, last mtime end).
<!-- SECTION:FINAL_SUMMARY:END -->
