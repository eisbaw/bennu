---
id: TASK-0151
title: >-
  Planned switchover: final cut, standby confirms, primary steps down, no fence,
  no loss
status: To Do
assignee: []
created_date: '2026-12-14T23:03:10Z'
updated_date: '2026-12-14T23:29:51Z'
labels:
  - availability
dependencies: []
priority: medium
ordinal: 149000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Cooperative role swap for maintenance and for the witness's 'primary's connectivity is worse' decision: the primary stops the guest, takes a final cut, the standby commits and ACKs it, the witness moves the term to the standby, the primary releases nothing more and stops (or becomes the new standby via rejoin, TASK-0116), the standby promotes and the held frames of the final epoch are emitted by the new primary (packet journal path). No fence needed since the old primary steps down by itself, but the witness term still guards it. Measures the client-visible gap.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Operator- or witness-triggered switchover on a running kv/txn workload: no acknowledged transaction lost, one emitter at a time (checker PASS), client gap measured (~3 runs)
- [ ] #2 Switchover then switch back (old primary rejoined as standby) works twice in a row
- [ ] #3 Standby does not ack the final cut within a stated bound: the primary resumes, term unchanged, nothing lost
- [ ] #4 Primary killed or frozen after the final cut, before confirming step-down: the standby takes the ordinary fenced claim, PASS
- [ ] #5 Planted 'old primary releases the final epoch after handover': two-emitters, red then green
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner decision 2026-12-15: operator-triggered only, not MVP, not a witness decision. 'No fence needed' holds only once the primary has confirmed its gate is closed and QEMU stopped.
<!-- SECTION:NOTES:END -->
