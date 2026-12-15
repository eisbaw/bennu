---
id: TASK-0129
title: 'Split bennu-rig: production pieces apart from the rig, checks and experiments'
status: To Do
assignee: []
created_date: '2026-12-14T21:49:28Z'
updated_date: '2026-12-15T06:45:34Z'
labels:
  - tidy
dependencies: []
priority: low
ordinal: 127000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
bennu-rig holds the shipping path (supervisor, receiver, detect, probe, promote, journal, witness, fence, rejoin, archive, delta, qmp) in one crate with the test rig (rig, topology, netlink, capture, scenarios, selftest), the checks (oracle, gate*, crashpoint) and the PoC experiments (poc, poci, poc_report, profile). Fine for prototyping; before production use split into a production crate and a rig/check crate so the shipping binary carries no rig or plant code. Pure churn while the design moves, so do it only once it settles.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Production code in its own crate with no dependency on rig, check or PoC modules; plants stay out of the production crate
- [ ] #2 e2e green; no behaviour change
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable MPED review: supervisor::run carries every experiment (3 captures, 4 gate drivers, 5 policies, PoC-F/G/H, live seed, rejoin base, ~20 inline plants); epoch state lives in QEMU, gate::Plug and gate.log; promote.rs/PRD doc drift (prepare now runs after the claim). After TASK-0137, move non-shipping paths out, make QEMU the single owner of epochs.
<!-- SECTION:NOTES:END -->
