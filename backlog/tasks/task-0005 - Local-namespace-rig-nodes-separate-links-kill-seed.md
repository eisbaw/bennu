---
id: TASK-0005
title: 'Local namespace rig: nodes, separate links, kill, seed'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-13T01:03:47Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0001
ordinal: 5000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD 'Two rigs' local rig, Rust driver. Everything runs under one unprivileged holder (unshare -Urnm, tmpfs on /run/netns; enter nix develop first). Namespaces: primary, standby, witness, client, switch. Switch namespace has a bridge; client, primary uplink and standby uplink attach to it; each node bridges its QEMU tap to its uplink. Links (replication, witness, primary uplink, standby uplink) cut at the switch side; netem on both veth ends. Per-node packet capture on the switch. Kill = SIGKILL of the node's QEMU plus explicit link-down. Faults are event-triggered; seed -> schedule is a pure function. Note AppArmor restriction on unprivileged userns (Ubuntu 23.10+) for lab/CI hosts.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Killing the holder mid-run leaves no namespaces, links or processes; two concurrent rig runs both work
- [ ] #2 Cutting one link leaves the others working, verified by traffic not config inspection
- [ ] #3 An endpoint moved from the primary to the standby namespace stays reachable from the client at the same IP/MAC (bridge relearns)
- [ ] #4 Seed -> schedule unit tests: same seed same schedule, different seeds differ
- [ ] #5 Switch capture attributes packets to nodes; a planted two-emitter run is flagged
- [ ] #6 Fails loudly (not skip-and-pass) if /dev/kvm or user namespaces are unavailable
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: crates/workspace-anchor is a placeholder (cargo rejects an empty workspace); delete it when the first real crate lands. Workspace members = crates/*, edition/publish via [workspace.package]. Cargo deps are vendored for nix flake check via importCargoLock on Cargo.lock: keep Cargo.lock committed, git deps need outputHashes. Add the rig run as the body of the e2e recipe; the Justfile records a 10-minute budget that nothing enforces yet.

forward-carried from TASK-0006: the rig writes 'manifest' (remus_harness::manifest::Manifest::render) before starting the client and appends 'rig.log' (rig_log::header() then RigEvent::line(), flush per line). Nonce: 'remus-harness nonce' per run, never from the seed. Kill trigger: tail client.log for the K-th 'ack' line. Checker needs: kill <primary>, pid-gone <primary> at/after the kill, link-down for every manifest link of the primary (last event of each link must be down), promoted <node>, emitted-after-kill <primary> <n> and first-reply-after-kill <node> from the switch capture. Timestamps CLOCK_REALTIME ns (SystemTime), same as the client. Justfile recipes run by nix flake check must not use a shebang (no /usr/bin/env in the sandbox).
<!-- SECTION:NOTES:END -->

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:25Z

---

PoC review: on this dev host (NixOS) /run/netns does not exist, so 'tmpfs on /run/netns' cannot be mounted inside unshare -Urnm and 'ip netns add' fails (mkdir /var/run/netns: Permission denied). Mounting a tmpfs over /run would hide /run/current-system (PATH). What worked in a quick check: anonymous namespaces held by child processes, 'ip link add ... netns <pid>' and 'nsenter -t <pid> -n'. In the same check, inside the unprivileged userns: veth, ifb, clsact, matchall, mirred redirect, netem and sch_plug all loaded and worked.

---
<!-- COMMENTS:END -->
