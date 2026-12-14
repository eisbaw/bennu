---
id: TASK-0035
title: 'Hardening: acceptance checker evidence-consistency gaps after v2 freeze'
status: To Do
assignee: []
created_date: '2026-12-13T04:57:09Z'
updated_date: '2026-12-14T22:20:46Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
priority: low
ordinal: 35000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred deep-gate findings from TASK-0006 rounds 2-4 (QA + MPED). None changes a current verdict on honest evidence; each lets a buggy rig or future supervisor slip a wrong verdict. Format changes here need the --no-ff merge workflow (PRD decision 11).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 promoted-before-kill becomes a FAIL rule once a supervisor (project code) decides promotion (FORMATS Known gaps H1)
- [ ] #2 A node not in the manifest named in emitted-after-kill / first-reply-after-kill is bad-evidence
- [ ] #3 capture-too-early is checked even when there is no query (unprotected / multi-promoted runs)
- [ ] #4 Fast-forward merges cannot bypass the commit rule (gate checks first-parent merge shape) or the limitation is documented with reason
- [ ] #5 Fixtures: query before promoted; promoted node itself killed/dead; kill of unknown node; trailing space after 'end done' rejected
- [ ] #6 Lab: ack-before-reply-frame tolerance or capture placement decided before lab runs
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0008: an INVALID verdict still reports failover-latency-ns (the unprotected-noop-kill journey reports about 9 ms for a run in which nothing failed over: it is the primary's next reply). FORMATS says latency is recorded on every run; consider 'none' when the verdict is INVALID, or say in FORMATS that it is meaningless there.

merged from TASK-0038 (TASK-0051 triage): drop remus-harness check's per-file path form, keep only --run DIR (fakes.rs and acceptance/README.md still use the path form), removing EvidencePaths and the base/label split in judge().

merged from TASK-0030 (TASK-0051 triage): (1) client reply timeout is per read(), so a trickling peer stretches one reply past --reply-timeout-ms: per-reply deadline. (2) Store::pop_last exists only for test fakes. (3) acks-none mode undefined. (4) run nonce in the verdict output. (5) record FAIL reasons masked by INVALID as informational lines.

TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority high: AC1 (promoted-before-kill as FAIL) becomes live the moment project code decides promotion, which is what wave-3 failure detection (TASK-0052 AC5, witness heartbeat) does; AC6 (ack-before-reply-frame tolerance) must be decided before lab runs. Absorbs TASK-0030 and TASK-0038; the rest is low.

Orchestrator 2026-12-13: AC1 and AC2 are pulled into wave 3 by TASK-0069 (checker for partition and fence runs).
<!-- SECTION:NOTES:END -->
