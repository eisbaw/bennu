---
id: TASK-0094
title: Witness lease on stable storage; measure its sync cost
status: To Do
assignee: []
created_date: '2026-12-13T23:53:06Z'
updated_date: '2026-12-15T22:31:42Z'
labels:
  - hardening
  - wave-4
  - parked
  - mvp
dependencies: []
priority: high
ordinal: 93000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. The rig keeps the witness's lease on a tmpfs: it survives a witness process restart (shown in fence-partition), not a host power loss. On the dev host's ZFS the stage+fsync+rename+dir-fsync pair added ~200 ms between fence and grant. A real witness must sync to stable storage; measure that cost on the lab witness (TASK-0012) and keep it out of the takeover budget or bound it.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Witness killed (-9) and restarted with its state on a real file system: a second claim of the granted term is refused; fence -> grant time with the fsync measured, 10 claims
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium: a real witness restarts. Lean: the rig's ~200 ms was ZFS on the dev host; measure on the witness box's file system.

COMPASS review 2026-12-16 (549de2d). Underrated: on the dev host's ZFS the lease fsync added about 200 ms between fence and grant; a hidden failover cliff once the witness leaves tmpfs. Measure now on a real fs.
<!-- SECTION:NOTES:END -->
