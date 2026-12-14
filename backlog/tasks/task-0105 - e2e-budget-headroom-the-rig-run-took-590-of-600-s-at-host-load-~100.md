---
id: TASK-0105
title: 'e2e budget headroom: the rig run took 590 of 600 s at host load ~100'
status: To Do
assignee: []
created_date: '2026-12-14T03:13:32Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 104000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
On merge 27fba23 the selftest rig run took 590 s against the 10 min budget (Justfile e2e) with the host at load 90-116 from other jobs; about 363 s on a quieter host earlier the same day. The PoC-G journeys (TASK-0076) add about 90 s (1 s cuts, 1.2 s delay, kill on ack 6; their planted window must be one cut period, as at 300 ms an e2e at load 116 voided the plant). Options: run independent journeys in parallel, shorten the PoC-G journeys with a TCP-only delay (heartbeats unshaped) so the seed is not slowed, or drop journeys whose bite another covers. Also seen once at load: poc-a2-oracle and poc-a2-drop-page torn-cut failures (hyp E-5a5f297b), 14/14 standalone.
<!-- SECTION:DESCRIPTION:END -->
