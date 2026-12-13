---
id: TASK-0023
title: 'Spike: sch_plug output gate on the rig, with a gate oracle'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T23:42:00Z'
updated_date: '2026-12-13T07:21:24Z'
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
- [x] #1 On the rig, packets queued before block reach the switch only after release and later packets stay held; shown by switch capture for ARP and IPv4
- [x] #2 Gate oracle flags a planted early release naming the packet and epoch, and passes an honest run; fixtures live in acceptance/ and run in just test or just e2e
- [x] #3 Behaviour at the limit and on a second block before release measured; limit and one-epoch rule fixed in the gate driver, which fails loudly on a dropped packet
- [x] #4 Findings recorded in hyp with evidence; replication link shown unaffected while the uplink is plugged
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. hyp: record hypothesis, falsification criteria and thresholds before measuring.
2. Gate driver (remus-rig gate.rs pure epoch state machine + tc argv + tc -s parser; Rig methods gate_install/block/release/open): sch_plug as root qdisc on the node-side uplink 'up' (all guest frames, every protocol, cross it; no IFB needed), explicit byte limit, strictly one epoch in flight, fails loudly on drops.
3. Gate oracle (remus-harness gate.rs, pure): gate.log (stop/block/cont/ack/release per epoch) + frames (emitter capture on the node's guest port, switch capture on <node>-up) -> findings naming frame and epoch; CLI remus-harness gate-check --run DIR.
4. acceptance/: FORMATS gate section, hand-written gate fixtures (honest, early frame, missing frame, log-rule cases), gate.expected for rig runs. Own commit on a branch, merged --no-ff (Decision 11).
5. Rig scenarios: gate-kernel (stand-in: ARP+IPv4 held/released, limit drop, second block, driver fails on drop), gate (VM, QMP stop/block/cont/ack over repl/release, oracle passes, measurements), gate-early-release (planted release before ack, flagged by name). Add to selftest within budget.
6. Assess hyp with linked evidence; notes and forward-carry to 0019/0024.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0005: Rig (crates/remus-rig/src/rig.rs) gives per-link switch captures (capture/<link>.pcap, -Q in, ns stamps, --immediate-mode) parsed by remus_rig::pcap; the rig's own cuts use clsact on the switch-side port, so put the plug qdisc on the node-side uplink (in the node ns, 'up' is a br0 port there) or as root on the switch side, not clsact. Run 'tc' via Rig::run(ns, argv); every command lands in commands.log.

forward-carried from TASK-0004: a real guest VM is now available as the emitter behind the primary's bridge: Rig::boot_vm(PRIMARY, ...) puts QEMU on a persistent tap named 'guest' in br0. The guest is IPv4 only (no IPv6 RS/DAD/MLD), so after boot it is silent unless spoken to: drive traffic with remus-harness client. A stand-in namespace is still cheaper if the spike needs no guest semantics.

Landed: 4c2494e (acceptance), 09669af (code), merge dd89aac (--no-ff, Decision 11).

Design: sch_plug as root qdisc of the primary's node-side uplink 'up' (br0 port). All guest frames of every protocol cross it, so no IFB/mirred/classifier (and no Xen proto-ip bypass). IFB+mirred+plug also work unprivileged here, but were not needed. iproute2 keywords: block (TCQ_PLUG_BUFFER), release (RELEASE_ONE), release_indefinite, limit <bytes>.

Oracle epoch boundary is the supervisor's cont stamp, not stop: a frame sent before the stop can be seen at the emitter after it and still be counted into epoch E by the plug (correct). Using stop gives false early-frame findings. Contract: frame of epoch E reaches the switch strictly after ack E (the standby commit), not merely after release E.

Measured (hyp H-8cd0aef7, H-2e089945): ARP+IPv4 held until release; second block before release -> release lets out the second epoch's count (3) from the first epoch's head (p1..p3): boundary broken; limit 4000 B: 3 x 1042 B queued, 7 dropped (limit counts skb->len bytes); honest KVM run 42 epochs, 43/43 frames after ack, 0 drops; 42/42 repl acks while frames held. hold p50 41.9 ms p99 50.7 ms (20 ms run window), release latency p50 3.9 ms max 5.5 ms, tc block p50 4.5 ms, release+drop check p50 8.8 ms, ack (ping repl) p50 5.7 ms; request/reply 22.6 txn/s gated vs 2749 ungated.

hyp: H-8cd0aef7 falsified on its pre-registered cost criterion F4 only (block+release 13.3 ms > 10 ms: one nsenter+tc spawn per command); correctness split into H-2e089945 (supported by the same evidence); follow-up H-4ab51b6f (persistent netlink/tc -batch driver < 1 ms) untested. Gap G-0e45b8c0: late-block-only-delays argued, not reproduced.

Gotcha found and fixed: the node bridge br0 with multicast snooping joins 224.0.0.106 (MRD) and sends IGMPv3 reports out of the uplink a few seconds after rig build; they land in gate epochs (gate-kernel failed 3/6 runs; would be an unknown-frame FAIL in a VM gate run). 'ip link set br0 multicast off' does NOT stop it; creating br0 with mcast_snooping 0 does (0 stray in 10/10). hyp H-2ee5b248.

Gate runs: e2e #1 exit 1: gate-kernel (the IGMP frame, real, fixed) + migration-no-announce known flake ('announce off, yet the standby sent ... arp_before_reply: 1') and its replay step. e2e #2 exit 0: selftest 18 checks ok, 139 tests passed, 0 failed.

Limitations: driver spawns nsenter+tc per command (~4 ms each); gate on the uplink root conflicts with Rig::netem on primary-up (both want the root qdisc); pairing by frame bytes assumes no segmentation change between tap and uplink (large TCP sends with offload would show missing+unknown); oracle trusts the ack lines in gate.log; one run's metrics, not distributions over runs; ack is a repl ping stand-in, not a checkpoint ACK.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
sch_plug output gate on the primary's node-side uplink with a Rust driver (one epoch in flight, explicit 4 MiB byte limit, fails loudly on drops) and a gate oracle (remus-harness gate-check) judging gate.log + tap/switch captures: no frame of epoch E (by cont stamps) may reach the switch before ack E. 15 hand-computed fixtures in acceptance/gate (just test); rig scenarios gate-kernel, gate (KVM, PASS) and gate-early-release (planted, FAIL naming frame and epoch) in just e2e. Kernel traps measured: limit drops by skb bytes; second block before release breaks the epoch boundary. Repl link unaffected while plugged. hyp H-8cd0aef7 falsified on cost only (tc spawns ~13 ms/epoch); correctness H-2e089945 supported. Fixed a rig leak: node bridge IGMP through the gate (mcast_snooping 0). Commits 4c2494e, 09669af, merge dd89aac. Follow-ups TASK-0039, TASK-0040, hyp H-4ab51b6f.
<!-- SECTION:FINAL_SUMMARY:END -->
