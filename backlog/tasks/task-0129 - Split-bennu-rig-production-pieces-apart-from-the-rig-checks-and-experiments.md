---
id: TASK-0129
title: 'Split bennu-rig: production pieces apart from the rig, checks and experiments'
status: To Do
assignee: []
created_date: '2026-12-14T21:49:28Z'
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
