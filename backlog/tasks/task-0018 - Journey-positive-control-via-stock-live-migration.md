---
id: TASK-0018
title: 'Journey: positive control via stock live migration'
status: To Do
assignee: []
created_date: '2026-12-12T22:42:20Z'
updated_date: '2026-12-12T22:54:05Z'
labels:
  - journey
  - wave-1
dependencies:
  - TASK-0008
ordinal: 18000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TESTING.md 'Prove the check bites': the rig must be shown capable of a PASS before any project code exists, otherwise the first failover failure is undiagnosable (rig or system?). While the client runs, live-migrate the guest with stock QEMU from the primary to the standby namespace, then stop the primary. Proves network takeover through the switch, same-connection detection and the checker's PASS path.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just e2e runs the scenario and asserts verdict PASS on the same connection with all acknowledged IDs present in the standby guest (via the ID query)
- [ ] #2 Switch capture shows replies after migration coming from the standby uplink
- [ ] #3 Failure to relearn the MAC (announce-self disabled) is shown to produce FAIL, not PASS
<!-- AC:END -->
