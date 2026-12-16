---
id: TASK-0141
title: >-
  Link security: replication, heartbeats, witness and fence traffic through a
  host WireGuard tunnel
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-14T22:19:39Z'
updated_date: '2026-12-16T05:33:28Z'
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
- [x] #1 Eval cells fused-kv and pocj-kv with the replication and heartbeat path through WireGuard on the rig (3 runs each): hold p50, seed MB/s and false detections against the clear baseline, table in eval/comparison.md
- [ ] #2 A batch ack, a heartbeat and a claim sent from outside the tunnel are not accepted (refused or unheard), shown by one test each
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
AC1 first: rig-side WireGuard tunnel (tunnel.rs) between the data nodes over the replication segment, MTU 8920, keys generated per run with wg genkey; eval suffix -wg maps the receiver, heartbeat and probe addresses to the tunnel (witness stays clear); run fused-kv and pocj-kv x3 clear and -wg, table in eval/comparison.md. AC2 (spoofed-source tests) after, if it stays small.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0142 session (not started; scoping notes): WireGuard works in the rig's unprivileged user netns on this host (wireguard module loaded; 'unshare -Urn ip link add wg0 type wireguard' succeeds); the flake needs wireguard-tools for 'wg'. Binding listeners to the tunnel address does not by itself stop a spoofed-source packet for the tunnel address arriving on the clear veth (Linux weak host model): set rp_filter=1 (strict) in each node netns or an nft rule dropping tunnel-addressed packets not from wg0, and make AC 2's tests send spoofed-source packets, not just packets to the clear address. Eval cells use poc.rs's legacy assembly with repl-segment addresses: a cell suffix (e.g. -wg) that maps the supervisor/receiver/heartbeat addresses to the tunnel ones is the smallest change; repl MTU 9000 -> wg MTU 8920.

AC1 done (commit b28d9d9): tunnel.rs (wg0 between the data nodes over the replication segment, per-run keys, MTU 8920), eval suffix -wg switches the rig's replication addresses (receiver, heartbeat, probe) to the tunnel; witness/fence stay clear. fused-kv/pocj-kv clear vs wg x3, load 3.4-5.0, 12/12 ran: hold and failover overlap, seed 175-340 vs 205-495 MB/s fused (overlapping, pocj the other way), 0 false detections, heartbeat gap max 12.3 vs 10.7 ms. Table in eval/comparison.md. Not done (AC2): the witness in the tunnel (three-node mesh: witness, both data nodes), rp_filter=1 or an nft rule per node netns, and one test each for a spoofed-source ack, heartbeat and claim from outside the tunnel. Also open: the shipping path needs no code (node.conf listen/peer/heartbeat/witness/probe on tunnel addresses), but no node journey runs that way yet. Measured on one host: veth+wg is protocol cost, not a NIC's; the real seed cost belongs to the lab (TASK-0140).
<!-- SECTION:NOTES:END -->
