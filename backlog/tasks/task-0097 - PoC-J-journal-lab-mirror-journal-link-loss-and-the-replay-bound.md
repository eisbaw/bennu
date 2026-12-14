---
id: TASK-0097
title: 'PoC-J journal: lab mirror, journal-link loss and the replay bound'
status: To Do
assignee: []
created_date: '2026-12-14T00:38:55Z'
updated_date: '2026-12-14T22:21:05Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 96000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The rig mirrors the client's switch port with tc mirred into a dedicated veth (standby-jrn). Untested: a real switch SPAN or a standby-side tap, a journal link that is down or drops (the standby then injects nothing and failover falls back to the client's retransmit, silently; only the injected count says so), and frames the primary consumed after the cut of E but journaled before the ack of E's parent (the replay bound assumes one batch in flight and the mirror reaching the standby no later than the primary; a missed frame costs a retransmit, not data). Segmentation offload frames are left out of a batch's held frames (QEMU warns). Ingress replay also replays frames the guest already has (TCP drops them); a non-TCP guest service would see them twice.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A journal-link cut journey shows failover falling back to the retransmit, and the run says so
- [ ] #2 The replay bound's assumption is checked or widened by a margin with a stated reason
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: low: the MVP's first two-host run goes without the packet journal (TASK-0140): failover then waits for the client's retransmit, about 220 ms on the rig, inside the 1 s target. Revisit when a lab can mirror client frames.
<!-- SECTION:NOTES:END -->
