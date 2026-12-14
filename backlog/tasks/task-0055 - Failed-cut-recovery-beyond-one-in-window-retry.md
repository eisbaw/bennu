---
id: TASK-0055
title: 'Failed cut: recovery beyond one in-window retry'
status: To Do
assignee: []
created_date: '2026-12-13T13:47:57Z'
updated_date: '2026-12-14T22:21:09Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
priority: low
ordinal: 55000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0046 recovers a failed x-remus-cut by retrying once with the guest still stopped; a second failure ends the supervisor. A persistent cause (ENOSPC on the cut file, a migration racing the cut) therefore stops protection rather than holding output while the guest runs. Options: cont and re-cut with the gate epoch kept closed (needs an epoch queue that can merge E into E+1; sch_plug cannot, PoC-E's queue could), or bounded retries with backoff while stopped. Measure the doubled pause of a retried cut.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority medium: a persistent cut failure ends protection. TASK-0061 reworks the in-QEMU epoch queue; whether a queue epoch can merge E into E+1 (the 'cont and re-cut with the epoch kept closed' option) should be decided while that code is open, not retrofitted.

Fable backlog refinement 2026-12-14: low: once a supervisor can restart on a live QEMU (TASK-0134, TASK-0139) a persistent cut failure is a restart and a re-seed, not a design problem of its own.
<!-- SECTION:NOTES:END -->
