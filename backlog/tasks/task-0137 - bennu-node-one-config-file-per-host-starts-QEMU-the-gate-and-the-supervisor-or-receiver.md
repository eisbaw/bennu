---
id: TASK-0137
title: >-
  bennu-node: one config file per host starts QEMU, the gate and the supervisor
  or receiver
status: To Do
assignee: []
created_date: '2026-12-14T22:18:52Z'
labels:
  - mvp
dependencies: []
priority: high
ordinal: 135000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The shipping path is started by rig code (poc.rs start_supervisor / start_receiver_on, rig.rs gate_install_queue, restart_incoming) with two dozen flags per process; nothing outside the rig can bring a node up. Add one entry point, 'bennu-rig node --config FILE' (or a small bennu-node binary), that reads a config (guest: RAM, vCPUs, kernel/initrd, MAC, tap; peer, witness and fence addresses; role at start: primary or standby; the shipping-path settings: fused cut, output-bg, live seed, pages raw|xlz4) and runs: QEMU with the pinned machine, the gate, and the supervisor (primary) or the resident standby with its receiver and detector. No new behaviour: the same code paths the rig uses, composed outside it. The rig's journeys then start their nodes through it, so the gate keeps testing what ships. Plain key=value or TOML read by hand; no service framework.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 pocj-isolate and fence-partition pass with both nodes started through the node entry point from config files written by the rig; the rig's own start functions for the shipping path are gone or call it
- [ ] #2 A config that names a setting the shipping path refuses (e.g. --inflight 2 with rejoin, pre-ship with xlz4) fails at start naming the setting
<!-- AC:END -->
