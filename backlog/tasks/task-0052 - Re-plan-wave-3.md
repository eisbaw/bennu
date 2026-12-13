---
id: TASK-0052
title: 'Re-plan: wave 3'
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-13T12:35:00Z'
updated_date: '2026-12-13T17:56:26Z'
labels:
  - replan
  - wave-2
dependencies:
  - TASK-0051
  - TASK-0049
  - TASK-0050
  - TASK-0011
ordinal: 52000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Re-plan task, not feature code. Re-invoke phase2-backlog-snowball with PRD.md, TESTING.md and the lessons, hyp assessments and notes from wave 2. Plan wave 3 to the depth the new knowledge supports, likely the lab (TASK-0011, TASK-0012, fencing) once hardware exists. Write no implementation in this task.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Wave 3 tasks exist in the backlog
- [ ] #2 Wave 3 ends with its own re-plan task unless the project is firm enough for a full breakdown
- [ ] #3 TESTING.md Lessons by wave updated with wave 2
- [ ] #4 TASK-0010, TASK-0021 and TASK-0012 each closed, carried or re-scoped with a reason; lab status recorded (inventory, or no lab yet)
- [ ] #5 Decided whether local failure detection (witness heartbeat on the rig) belongs in wave 3, with the reason; PRD 'Direction after wave 1' replaced by 'Direction after wave 2'
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Docs part: PRD Direction after wave 2, decisions 8/11/14 + open decisions; TESTING Wave 2 lessons; TASK-0012 carry+dep; note 0010/0021
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0050: (1) the output gate is filter-remus for every fork-cut run; PoC-A/A2 (stock migrate) still on sch_plug, retire them or give them an epoch command. (2) x-remus-release over QMP costs 1-2.5 ms more than a netlink plug release (hyp H-bc63db94 falsified, conf 0.7, loaded host): a faster release path is the hold lever; rerun the measurements on a quiet host. (3) queue unbounded: TASK-0061. (4) gate oracle now judges against the standby's acks file; the PoC journeys write it.

forward-carried from TASK-0049: the default cut policy is now output-bg (output + a background cut 1 s after the last cut while nothing is held; PRD decision 8). First reply after 16 s of a walking 32 MiB writer: 442 -> 175 ms p50; silent cost ~ the dirty rate (0.23-0.35 MB/s idle). It costs up to one in-flight background batch on the first reply when the dirty set does not grow. Only B=1 s measured; adaptivity parked in TASK-0064.
<!-- SECTION:NOTES:END -->
