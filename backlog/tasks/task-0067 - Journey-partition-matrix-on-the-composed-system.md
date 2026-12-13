---
id: TASK-0067
title: 'Journey: partition matrix on the composed system'
status: To Do
assignee: []
created_date: '2026-12-13T17:56:04Z'
updated_date: '2026-12-13T18:01:33Z'
labels:
  - journey
  - wave-3
dependencies:
  - TASK-0066
  - TASK-0061
ordinal: 67000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Run every single-link partition and node kill on the composed system (fork cut, filter-remus gate, output-bg default, detector, witness, fence). Cases: primary killed; primary isolated from clients; replication link down; standby killed; witness down; primary-witness link down; the old primary returning after promotion (heal the replication link); QEMU dies while the supervisor lives (heartbeats continue: show or state it). Each case's expected outcome goes in the manifest before running. Covers one standby kill, not TASK-0060's full receiver crash-point sweep. Reseeding a fresh standby while the primary runs (re-protect) is wave 4.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Each case's manifest declares {promoted node | none, delivered emitters, serving node queried}, and the checker (from TASK-0069) matches it; about 3 runs per case, outside the gate
- [ ] #2 Old primary returns after promotion: it does not emit (fenced, or no ack and no grant); checker PASS
- [ ] #3 One partition case and its plant are in just e2e
<!-- AC:END -->
