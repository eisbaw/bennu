---
id: TASK-0008
title: 'Journey: unprotected failover through the full rig'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-13T01:03:47Z'
labels:
  - journey
  - wave-1
dependencies:
  - TASK-0004
  - TASK-0005
  - TASK-0006
ordinal: 8000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Negative control through the whole rig before any checkpoint code exists. Boot the guest in the primary namespace, run the client, kill the primary after K acks with no standby. Wired into just e2e as a fixture asserting FAIL with reason 'no promoted node'. Also establishes failure artifacts (TESTING.md 'Failure artifacts') and the replay recipe. Friction found is filed: tasks if confirmed, hyp if tentative.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just e2e runs the scenario and asserts verdict FAIL with reason 'no promoted node' after at least K acks (not INVALID, not a crash)
- [ ] #2 Each run writes one artifact directory with every field TESTING.md lists
- [ ] #3 Replaying from the artifact directory alone reproduces the same verdict and reason
- [ ] #4 Friction found during the walk is filed (tasks or hyp entries)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: e2e currently is 'e2e: lint test' with no body; the rig journey goes in its body. The 10-minute budget comment in the Justfile is not enforced yet.

forward-carried from TASK-0006: unprotected run gives FAIL with reasons 'reply-timeout' (client ends timeout; its --reply-timeout-ms bounds the run) and 'no-promoted-node'; see acceptance/fixtures/unprotected-no-promoted-node for the exact evidence shape (no standby lines in manifest, no promoted event, no query file). Replay = 'remus-harness check' on the artifact dir's files; exit 0/1/2 = PASS/FAIL/INVALID. failover-latency-ns includes up to one client interval of idle time.
<!-- SECTION:NOTES:END -->
