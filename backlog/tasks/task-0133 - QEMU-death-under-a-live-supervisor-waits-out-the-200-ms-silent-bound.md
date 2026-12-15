---
id: TASK-0133
title: QEMU death under a live supervisor waits out the 200 ms silent bound
status: To Do
assignee: []
created_date: '2026-12-14T21:55:02Z'
updated_date: '2026-12-15T22:31:43Z'
labels:
  - wave-4
  - hardening
  - mvp
dependencies: []
priority: high
ordinal: 131000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Partition matrix (TASK-0067, partition-qemu-dies): when the primary's QEMU is SIGKILLed the supervisor exits on its broken QMP socket, heartbeats stop, the primary kernel answers the probe, and the claim waits the 200 ms silent bound: fault -> promoted 214-244 ms against 66-123 for a power pull. The supervisor could send a last heartbeat saying QEMU is gone (or keep heartbeating with a dead flag) so the standby claims at once.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 partition-qemu-dies fault -> detected under 60 ms in 3 runs
- [ ] #2 A planted supervisor that reports a live QEMU as dead is caught (spurious claim refused or fenced, never two emitters)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium. TASK-0117 (dying gasp) was the same problem stated as a mechanism and is archived into this one: the supervisor sees QMP EOF, sends a term-tagged 'primary dead' notice, the standby claims at once (still through the witness and the fence). AC 2 here covers TASK-0117's forged-notice check.

Fable backlog refinement 2 (2026-12-15): stays medium. With the witness as second detector (TASK-0150) the 'QEMU is gone' notice has to reach the witness as well as the standby, or the standby's question to the witness waits out the witness's own timeout and the gain is lost. AC 1's 60 ms is on the composed path, witness asked.
<!-- SECTION:NOTES:END -->
