---
id: TASK-0023
title: 'Spike: sch_plug output gate on the rig, with a gate oracle'
status: To Do
assignee: []
created_date: '2026-12-12T23:42:00Z'
updated_date: '2026-12-13T04:50:50Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0005
ordinal: 23000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Smallest test of PRD invariant 1's mechanism, before any checkpoint code. Needs the rig only (no guest: any emitter behind the primary node's bridge). Gate: sch_plug as the root egress qdisc of the primary's uplink veth, driven by 'tc qdisc change ... plug block|release' (IFB + ingress redirect only if the rig topology forces it). Protocol under test: block at the cut (emitter stopped), release when the standby stored that epoch; strictly one epoch in flight. Gate oracle (Rust, acceptance/): from an emitter-side capture, the switch capture and the supervisor's epoch log, flag any packet that reached the switch before its epoch was released. Every PoC reuses this gate and oracle. Observed on this host (kernel 7.3, unprivileged userns, see hyp): plug on a veth root qdisc starts plugged, holds ARP as well as IP, block+release lets out exactly the packets queued before block; tc's plug, ifb, clsact, matchall, mirred and netem all work unprivileged. Open: behaviour at the byte limit (prior art says drop; default limit is txqueuelen*MTU, tiny on IFB with qlen 32), a second block before release, and whether a late block (packet still in softirq) can only delay a packet, never release it early. Timebox: 1 day.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 On the rig, packets queued before block reach the switch only after release and later packets stay held; shown by switch capture for ARP and IPv4
- [ ] #2 Gate oracle flags a planted early release naming the packet and epoch, and passes an honest run; fixtures live in acceptance/ and run in just test or just e2e
- [ ] #3 Behaviour at the limit and on a second block before release measured; limit and one-epoch rule fixed in the gate driver, which fails loudly on a dropped packet
- [ ] #4 Findings recorded in hyp with evidence; replication link shown unaffected while the uplink is plugged
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0005: Rig (crates/remus-rig/src/rig.rs) gives per-link switch captures (capture/<link>.pcap, -Q in, ns stamps, --immediate-mode) parsed by remus_rig::pcap; the rig's own cuts use clsact on the switch-side port, so put the plug qdisc on the node-side uplink (in the node ns, 'up' is a br0 port there) or as root on the switch side, not clsact. Run 'tc' via Rig::run(ns, argv); every command lands in commands.log.

forward-carried from TASK-0004: a real guest VM is now available as the emitter behind the primary's bridge: Rig::boot_vm(PRIMARY, ...) puts QEMU on a persistent tap named 'guest' in br0. The guest is IPv4 only (no IPv6 RS/DAD/MLD), so after boot it is silent unless spoken to: drive traffic with remus-harness client. A stand-in namespace is still cheaper if the spike needs no guest semantics.
<!-- SECTION:NOTES:END -->
