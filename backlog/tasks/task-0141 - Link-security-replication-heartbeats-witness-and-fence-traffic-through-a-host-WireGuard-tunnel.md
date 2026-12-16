---
id: TASK-0141
title: >-
  Link security: replication, heartbeats, witness and fence traffic through a
  host WireGuard tunnel
status: To Do
assignee: []
created_date: '2026-12-14T22:19:39Z'
updated_date: '2026-12-16T04:39:05Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0142 session (not started; scoping notes): WireGuard works in the rig's unprivileged user netns on this host (wireguard module loaded; 'unshare -Urn ip link add wg0 type wireguard' succeeds); the flake needs wireguard-tools for 'wg'. Binding listeners to the tunnel address does not by itself stop a spoofed-source packet for the tunnel address arriving on the clear veth (Linux weak host model): set rp_filter=1 (strict) in each node netns or an nft rule dropping tunnel-addressed packets not from wg0, and make AC 2's tests send spoofed-source packets, not just packets to the clear address. Eval cells use poc.rs's legacy assembly with repl-segment addresses: a cell suffix (e.g. -wg) that maps the supervisor/receiver/heartbeat addresses to the tunnel ones is the smallest change; repl MTU 9000 -> wg MTU 8920.
<!-- SECTION:NOTES:END -->
