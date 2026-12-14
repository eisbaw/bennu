---
id: TASK-0068
title: 'Re-plan: wave 4'
status: Done
assignee: []
created_date: '2026-12-13T17:56:05Z'
updated_date: '2026-12-14T23:29:53Z'
labels:
  - replan
  - wave-4
dependencies:
  - TASK-0067
  - TASK-0081
priority: low
ordinal: 68000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Re-plan task, not feature code. Re-invoke phase2-backlog-snowball with PRD.md, TESTING.md and the lessons, hyp assessments and notes from wave 3. The lab (TASK-0011, TASK-0012, milestone 3) is the likely next step once hardware exists. Write no implementation in this task.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Wave 4 tasks exist in the backlog
- [ ] #2 Wave 4 ends with its own re-plan task unless the project is firm enough for a full breakdown
- [ ] #3 TESTING.md Lessons by wave updated with wave 3
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
To consider for wave 4 (from the wave-3 review): re-protect (reseed a fresh standby while the primary runs), Remus-style degrade when the standby is lost, the lab.

COMPASS: re-scoped to close waves 3 and 4 and plan wave 5. Record the owner's reorder (speed cycle first) in PRD 'Direction after wave 2/4'. Pin the vocabulary stored / committed / applied / acked / re-emitted in FORMATS and the PRD.

forward-carried from TASK-0081: PoC-J met its target on the rig (fault -> next reply p50 about 83 ms vs about 220 ms; eval/comparison.md). What is left of failover is detection (the 50 ms heartbeat timeout, about 47 ms), fence+grant (about 5 ms) and promotion (about 20 ms, 8 of them a test-only resave, TASK-0096). The next lever is the detection timeout, not the client. The fault in PoC-J runs is isolation, not a kill (a kill plus fence breaks one-authority-change); eval rows pocj/fenced are fence-path rows, fused is the kill path without witness. Journal assumptions and lab work: TASK-0097.

forward-carried from TASK-0077: PoC-H measured (eval/comparison.md): xlz4 25-80x fewer bytes per cut, no hold gain on the veth rig; the hold gain needs a bandwidth-limited link (lab or a shaped link).

forward-carried from TASK-0076/TASK-0101: on 1 Gbit links xlz4 dominates raw on hold/bytes/txn/s (not on CPU or memory); K=2 dominated with one synchronous client (TASK-0102 for a workload with overlap). eval/comparison.md shaped-link section has the verdict table.

Fable backlog refinement 2026-12-14: this refinement (MVP definition, TASK-0134..0147, priorities) is the re-plan in substance. Close once the owner accepts it and the PRD 'Direction' section names the MVP; waves 4 and 5 labels are history.

Closed 2026-12-15 (owner decision): waves 3-5 were planned and run through the backlog loop and two Fable refinement passes (5129318, 8b69d3b); no separate re-plan pending.
<!-- SECTION:NOTES:END -->
