---
id: TASK-0012
title: 'Spike: measure fencing latency on the lab'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:29Z'
updated_date: '2026-12-14T22:21:01Z'
labels:
  - spike
  - needs-human
  - wave-3
  - mvp
dependencies:
  - TASK-0011
priority: high
ordinal: 12000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Milestone 0b, closes PRD open decision 2. Hypothesis: at least one fencing candidate stops the old primary from emitting traffic and writing protected storage well within the one-second budget. A continuous emitter runs on the old primary; latency is measured from 'decide to fence' to the last emitted packet seen by an independent capture on the same clock. Owner sign-off required before power-cycling real machines. Timebox: 3 days once hardware is available.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Falsification criterion, budget and number of trials committed in hyp before measuring
- [ ] #2 Latency distribution per candidate over the stated number of trials; raw data committed
- [ ] #3 PRD open decision 2 updated with the chosen mechanism, or with why the target is unreachable, or marked deferred because no lab exists
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Deferred by owner: starts only after TASK-0019 passes locally. PRD Decision 10.

Carried by TASK-0052 (wave-3 re-plan): still depends on TASK-0011. Lab status: no lab yet; owner input pending on TASK-0011. Wave 3 tests the fence protocol on the rig with a switch-port cut stand-in (TASK-0066); this spike measures a real mechanism's latency once hardware exists.

Fable backlog refinement 2026-12-14: high once TASK-0011 names hardware. The witness must confirm a fence only when the port forwards nothing more (PRD open decision 2, drain bound).
<!-- SECTION:NOTES:END -->
