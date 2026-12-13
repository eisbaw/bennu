---
id: TASK-0005
title: 'Local namespace rig: nodes, separate links, kill, seed'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-13T01:52:47Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0001
ordinal: 5000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD 'Two rigs' local rig, Rust driver (crates/remus-rig). Everything runs under one unprivileged holder (unshare --user --map-root-user --net --mount --pid --fork --kill-child --mount-proc; enter nix develop first); namespaces are anonymous, each held by one process and entered with nsenter (no /run/netns on NixOS, so no ip netns add). Namespaces: primary, standby, witness, client, switch. Switch namespace has a bridge per segment (client uplinks, replication, witness); each node bridges its QEMU tap to its uplink. Links (replication, witness, primary uplink, standby uplink) cut at the switch side as a tc drop on the switch-side port; netem on both veth ends. Per-link packet capture on the switch, in front of the cut. Kill = cut every link of the node, then SIGKILL of the node's QEMU. Faults are event-triggered; seed -> schedule is a pure function. Note AppArmor restriction on unprivileged userns (Ubuntu 23.10+) for lab/CI hosts.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Killing the holder mid-run leaves no namespaces, links or processes; two concurrent rig runs both work
- [x] #2 Cutting one link leaves the others working, verified by traffic not config inspection
- [x] #3 An endpoint moved from the primary to the standby namespace stays reachable from the client at the same IP/MAC (bridge relearns)
- [x] #4 Seed -> schedule unit tests: same seed same schedule, different seeds differ
- [x] #5 Switch capture attributes packets to nodes; a planted two-emitter run is flagged
- [x] #6 Fails loudly (not skip-and-pass) if /dev/kvm or user namespaces are unavailable
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Dev shell gets the rig tools (iproute2, util-linux, tcpdump, iputils, procps). 2. crates/remus-rig: pure core (seed->schedule, topology+paths, pcap parse, capture attribution/two-emitter, ack trigger) with unit tests; IO shell (holder = unshare -Urnmpf --kill-child --mount-proc, namespaces held by sleeper PIDs + nsenter, no /run/netns; veth to a switch ns with bridges per segment; cut = tc clsact drop on the switch-side port so the switch capture (tcpdump on that port, ingress) sits on the node side of the cut). 3. remus-rig selftest in just e2e: preflight negatives (fake /dev/kvm, exhausted userns depth), holder-kill teardown check by /proc listing, two concurrent runs, link-cut matrix by traffic, netem on both ends, moved endpoint with and without announce, capture attribution + planted two-emitter, unprotected rehearsal writing manifest/rig.log judged by remus-harness check.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: crates/workspace-anchor is a placeholder (cargo rejects an empty workspace); delete it when the first real crate lands. Workspace members = crates/*, edition/publish via [workspace.package]. Cargo deps are vendored for nix flake check via importCargoLock on Cargo.lock: keep Cargo.lock committed, git deps need outputHashes. Add the rig run as the body of the e2e recipe; the Justfile records a 10-minute budget that nothing enforces yet.

forward-carried from TASK-0006: the rig writes 'manifest' (remus_harness::manifest::Manifest::render) before starting the client and appends 'rig.log' (rig_log::header() then RigEvent::line(), flush per line). Nonce: 'remus-harness nonce' per run, never from the seed. Kill trigger: tail client.log for the K-th 'ack' line. Checker needs: kill <primary>, pid-gone <primary> at/after the kill, link-down for every manifest link of the primary (last event of each link must be down), promoted <node>, emitted-after-kill <primary> <n> and first-reply-after-kill <node> from the switch capture. Timestamps CLOCK_REALTIME ns (SystemTime), same as the client. Justfile recipes run by nix flake check must not use a shebang (no /usr/bin/env in the sandbox).

Landed in 40b338e (crates/remus-rig; just e2e runs 'remus-rig selftest', ~17 s of the budget). Decisions: holder = unshare --user --map-root-user --net --mount --pid --fork --kill-child --mount-proc exec'd in place of 'remus-rig scenario'; teardown is PID-namespace death, no cleanup code. Anonymous netns held by 'sleep' + nsenter -t PID -n (no /run/netns on NixOS; tmpfs over /run hides /run/current-system). Cut = tc clsact matchall drop both directions on the switch-side port (not ip link down): the port stays up, the bridge keeps learned MACs (so a missing announce is not masked by a flush), and the per-link tcpdump on that port (-Q in) sits in FRONT of the cut, so it records what a cut node still sends. Kill = cut all node links, detach the guest NIC, stamp kill, SIGKILL, reap, pid-gone.
Gotchas: (1) tcpdump needs --immediate-mode, else SIGTERM loses up to a TPACKET_V3 block (1 s) of frames, and 'dropped by kernel' does not count them; a 100 ms settle precedes the stop. (2) the stand-in guest's TCP stack is its netns kernel: after SIGKILL it sent FIN/retransmits (switch capture: emitted-after-kill primary 5) until the node-side guest veth was deleted before the kill; with real QEMU drop the detach (comment in kill_node). (3) 'ip link set up up' fails: 'up' is a keyword; always pass 'dev'. (4) ICMP rate limiting hid one-way leaks; net.ipv4.icmp_ratelimit=0 in every rig netns. (5) checks after a cut need a 20 ms grace: replies to frames sent just before the cut land just after it. (6) userns refusal is tested for real by nesting to the kernel's depth limit (32, ENOSPC); /proc/sys/user is read-only inside a userns. (7) bridges have STP off, ports forward at once.
Rejected: ip netns add (needs /run/netns), ip link down cuts (capture behind the cut, MAC flush), AF_PACKET in Rust (tcpdump + a pure pcap reader is simpler and leaves pcap artifacts), libc (std + shelling out keeps every command in commands.log).
Format fit (acceptance/ untouched): v1 has no kill trigger field, so 'kill <node> after-ack <seq>' is written as a note; first-reply-after-kill stamped with frame time conflicts with non-decreasing stamps (Rig::append fails loudly) -> TASK-0028. after-ack is the ack that fired the trigger; 1-2 more acks can land before the kill stamp (~11 tc/ip commands), which v1 counts as before the kill.
Reviews: mped-architect and qa-test-runner, no gate-breaking findings. Fixed: one-way cuts passed every check (now the capture scenario checks both directions by client ICMP and guest TCP, shown to fail for ingress-only and egress-only sabotage); rig.log always open; client stderr to a file; trigger read errors other than NotFound fail; teardown kills the hold holder on every error path and hold gives up after 120 s; driver found by ppid; kill trigger typed; capture evidence in one place; e2e uses cargo run. Filed TASK-0028 (format v2), TASK-0029 (tools from the dev shell). hyp: E-6340edd0 (stand-in FINs after kill), H-d09b4b46 (orphaned sockets may keep a guest netns alive with no process, invisible to the /proc teardown check; unverified).
Limits: the stand-in is not QEMU; the two-emitter rule flags a deliberate migration back (A,B,A); the teardown check cannot see a netns held only by kernel sockets.
<!-- SECTION:NOTES:END -->

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:25Z

---

PoC review: on this dev host (NixOS) /run/netns does not exist, so 'tmpfs on /run/netns' cannot be mounted inside unshare -Urnm and 'ip netns add' fails (mkdir /var/run/netns: Permission denied). Mounting a tmpfs over /run would hide /run/current-system (PATH). What worked in a quick check: anonymous namespaces held by child processes, 'ip link add ... netns <pid>' and 'nsenter -t <pid> -n'. In the same check, inside the unprivileged userns: veth, ifb, clsact, matchall, mirred redirect, netem and sch_plug all loaded and worked.

---
<!-- COMMENTS:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Local namespace rig in crates/remus-rig (40b338e), run by just e2e as 'remus-rig selftest': holder with PID-namespace teardown, anonymous pid-held netns, switch with per-segment bridges, tc-drop cuts with per-link captures in front of them, netem on both ends, kill = cut + SIGKILL, pure seed->schedule, capture attribution and two-emitter detection, unprotected rehearsal judged by remus-harness check. All six ACs verified by traffic/captures/proc listings, each check shown to fail under sabotage. Follow-ups TASK-0028, TASK-0029; hyp H-d09b4b46.
<!-- SECTION:FINAL_SUMMARY:END -->
