---
id: TASK-0035
title: 'Hardening: acceptance checker evidence-consistency gaps after v2 freeze'
status: To Do
assignee: []
created_date: '2026-12-13T04:57:09Z'
updated_date: '2026-12-13T08:14:47Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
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
<!-- SECTION:NOTES:END -->
