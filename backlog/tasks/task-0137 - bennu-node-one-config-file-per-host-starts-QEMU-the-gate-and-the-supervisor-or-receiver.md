---
id: TASK-0137
title: >-
  bennu-node: one config file per host starts QEMU, the gate and the supervisor
  or receiver
status: To Do
assignee: []
created_date: '2026-12-14T22:18:52Z'
updated_date: '2026-12-15T06:45:32Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0138/TASK-0093: what the node must do for re-protection, so far done by the rig in reprotect.rs: (1) a receiver that exits 3 (resync-needed) is restarted as a fresh standby: a fresh all-zero RAM file of the guest's size, a fresh resident QEMU on it (-S -incoming defer, x-ignore-shared, announce-rounds 0), a fresh store dir, and 'receive --term lease' (the term from the witness's lease); (2) after power-on the same start, no state carried; (3) the supervisor needs nothing: it retries the standby's address every --reprotect-ms and re-seeds whoever answers the hello of its term. Not built: re-protection after a failover (the promoted standby has no supervisor and its QEMU no filter-bennu; the old primary's node is fenced and must be lifted by the fence owner on the witness's word).

Fable MPED review 2026-12-15 (186d8d2), blockers for the node agent: (C3) node start must take role and term from the witness lease; the supervisor refuses unless it is the holder; the gate installs holding unless the lease says otherwise (a power-cycled old primary from static config would otherwise run ungated). (C4) the receiver recreates its RAM file and refuses a non-empty store at start (stale files + --term lease look current). Also: witness::record names senders by rig IPs (topology::node_at) and heartbeats carry neither node nor term; run_fence_agent waits for the rig's 'logged <node>' on stdin; Gate::attach needs a rig-made gate.log; supervisor.log/receiver.log are create_new (restart fails without rotation); standby boot exists only in reprotect::restart_standby.
<!-- SECTION:NOTES:END -->
