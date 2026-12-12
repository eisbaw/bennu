---
id: TASK-0005
title: 'Local namespace rig: nodes, separate links, kill, seed'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-12T22:41:49Z'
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
