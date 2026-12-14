---
id: TASK-0096
title: >-
  PoC-J promotion: drop the test-only device-state resave and parse the re-emit
  frames before cont
status: To Do
assignee: []
created_date: '2026-12-14T00:38:54Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 95000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
In PoC-J runs the shipping-path promotion still saves the standby's device state back after the load (promote::load_and_cont, split resaved-t, about 8 ms on the rig) for a compare the production path does not run (no vmdesc), and after_promotion reads and parses the batch record only after announce (re-emitted about 8 ms after announced-t in a debug build). Both sit between the grant and the client's next reply. Skip the resave where no compare follows; read the frames between the grant and cont. Measure fault -> next reply before and after (eval-pocj-*).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 No device-state resave on the production promotion path; the compare journeys keep it
- [ ] #2 Re-emit frames parsed before cont; fault -> re-emitted measured before and after
<!-- AC:END -->
