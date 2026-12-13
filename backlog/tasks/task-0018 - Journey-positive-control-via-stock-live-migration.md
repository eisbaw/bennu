---
id: TASK-0018
title: 'Journey: positive control via stock live migration'
status: To Do
assignee: []
created_date: '2026-12-12T22:42:20Z'
updated_date: '2026-12-12T23:43:26Z'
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

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:26Z

---

PoC review, unverified: AC 3 may not bite as written. If stopping the primary takes its switch port down, the bridge is expected to flush that port's learned MAC and flood the client's next frame, which reaches the standby without any announce, giving PASS. To make the fixture fail for the right reason keep the primary's uplink up (guest gone, port alive) with announce-rounds=0. Same effect in failover runs: kill = SIGKILL + link-down may hide a missing announce on the local rig, so PoCs record from the switch capture whether an announce was seen before the first reply.

---
<!-- COMMENTS:END -->
