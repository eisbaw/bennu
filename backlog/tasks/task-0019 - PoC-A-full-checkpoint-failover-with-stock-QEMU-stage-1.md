---
id: TASK-0019
title: 'PoC-A: full-checkpoint failover with stock QEMU (stage 1)'
status: To Do
assignee: []
created_date: '2026-12-12T22:53:16Z'
updated_date: '2026-12-12T23:31:11Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0008
  - TASK-0018
  - TASK-0016
ordinal: 19000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Rough PoC of PRD stage 1 with no QEMU patches. Cut: stop, migrate full machine state to a file/stream, cont; ship to the standby side. Output gate: sch_plug on an IFB fed from the primary tap's ingress, driven by the supervisor: one epoch in flight, match all protocols (not only proto ip); release epoch E once the standby side has stored checkpoint E completely. Promotion: start QEMU with -incoming from the last complete checkpoint, announce-self. Optional faster variant to try and measure: guest RAM on a shared memory-backend-file, migrate device state only (x-ignore-shared), copy the RAM file at the cut (unverified trick; record in hyp). Cut policy is a parameter (periodic first). Prior art only for tricks (docs/prior-art.md). Tentative findings to hyp.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker PASS on the local rig for a kill after K acks, over repeated seeded runs (count recorded)
- [ ] #2 Planted bug 'release epoch before the standby stored it' yields FAIL naming the lost ID
- [ ] #3 Pause per cut, checkpoint size and failure-to-next-reply measured and recorded
- [ ] #4 Known shortcuts and limits listed in task notes; confirmed follow-ups filed as tasks
<!-- AC:END -->
