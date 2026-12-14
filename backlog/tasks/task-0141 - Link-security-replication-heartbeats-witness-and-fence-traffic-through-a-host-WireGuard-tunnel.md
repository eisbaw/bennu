---
id: TASK-0141
title: >-
  Link security: replication, heartbeats, witness and fence traffic through a
  host WireGuard tunnel
status: To Do
assignee: []
created_date: '2026-12-14T22:19:39Z'
labels:
  - mvp
dependencies: []
priority: medium
ordinal: 139000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Replication is plain TCP, heartbeats plain UDP, witness and fence-agent requests one unauthenticated line each (witness.rs says so). Anyone on the segment can read guest RAM, forge an ack (output released early), hold off detection, or claim the lease. Cheapest sound answer for the MVP, with no protocol work: all four ride a WireGuard tunnel between the hosts and the witness (kernel crypto, pre-shared keys from the config), every listener binds the tunnel address only, and the detector's probe pings the peer's tunnel address. Not TLS inside the protocols; revisit only if the tunnel's cost shows. Measure it: per-packet cost on the hold, throughput ceiling against the seed, and whether the tunnel changes heartbeat gaps. TASK-0074's sequence check stays worthwhile; its source check is done by the bind.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Eval cells fused-kv and pocj-kv with the replication and heartbeat path through WireGuard on the rig (3 runs each): hold p50, seed MB/s and false detections against the clear baseline, table in eval/comparison.md
- [ ] #2 A batch ack, a heartbeat and a claim sent from outside the tunnel are not accepted (refused or unheard), shown by one test each
<!-- AC:END -->
