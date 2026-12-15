---
id: TASK-0137
title: >-
  bennu-node: one config file per host starts QEMU, the gate and the supervisor
  or receiver
status: Done
assignee: []
created_date: '2026-12-14T22:18:52Z'
updated_date: '2026-12-15T07:04:57Z'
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
- [x] #1 pocj-isolate and fence-partition pass with both nodes started through the node entry point from config files written by the rig; the rig's own start functions for the shipping path are gone or call it
- [x] #2 A config that names a setting the shipping path refuses (e.g. --inflight 2 with rejoin, pre-ship with xlz4) fails at start naming the setting
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0138/TASK-0093: what the node must do for re-protection, so far done by the rig in reprotect.rs: (1) a receiver that exits 3 (resync-needed) is restarted as a fresh standby: a fresh all-zero RAM file of the guest's size, a fresh resident QEMU on it (-S -incoming defer, x-ignore-shared, announce-rounds 0), a fresh store dir, and 'receive --term lease' (the term from the witness's lease); (2) after power-on the same start, no state carried; (3) the supervisor needs nothing: it retries the standby's address every --reprotect-ms and re-seeds whoever answers the hello of its term. Not built: re-protection after a failover (the promoted standby has no supervisor and its QEMU no filter-bennu; the old primary's node is fenced and must be lifted by the fence owner on the witness's word).

Fable MPED review 2026-12-15 (186d8d2), blockers for the node agent: (C3) node start must take role and term from the witness lease; the supervisor refuses unless it is the holder; the gate installs holding unless the lease says otherwise (a power-cycled old primary from static config would otherwise run ungated). (C4) the receiver recreates its RAM file and refuses a non-empty store at start (stale files + --term lease look current). Also: witness::record names senders by rig IPs (topology::node_at) and heartbeats carry neither node nor term; run_fence_agent waits for the rig's 'logged <node>' on stdin; Gate::attach needs a rig-made gate.log; supervisor.log/receiver.log are create_new (restart fails without rotation); standby boot exists only in reprotect::restart_standby.

Landed on task-0137-node: 'bennu-rig node --config FILE' (node.rs, pure parse/decide/argv + thin IO). Config: plain '<key> <value>' lines; qemu-arg one argument per line; 'supervise'/'receive' lines carry the shipping-path options (and in the rig the plants). Role from the witness's lease: primary only if 'role primary' and the lease names the node, else standby; while the witness is unreachable it retries every 1 s (a fenced node waits there). Primary: QEMU (pid file), gate filter-bennu added over QMP switched off, waits for 'boot-line' on the console, writes the gate log, runs 'supervise --term <lease term> --status FILE'. Standby: fresh all-zero RAM file, QEMU -S -incoming defer + x-ignore-shared + announce off, fresh store, 'receive --term lease'. Receiver exit 3 -> fresh standby (no rig action); supervisor exit 4 (new: lost-lease, stale-term refusal of its sole claim) -> stop QEMU, choose the role again; receiver exit 0 (promoted) -> status 'role primary term T protected no', QEMU kept. Anything else ends the node after it stopped its children. Logs: node-<name>.log (appended); role logs into <dir> if free, else <dir>/<name>-<k>. AC2: 'supervise --check yes' (new) runs check_config with no side effects; the node calls it before asking the witness (tests/node_config.rs: preship+xlz4, inflight 2+preship, unknown key, accepted control). Rig: Guest::Node (QMP and QEMU pid via the pid file, process-group kill, orphaned QEMU reaped by the rig as PID 1), nodes.rs writes node-<node>.conf, every fence journey (fence-*, partition-*, weather-*, pocj-*, reprotect-*, eval -pocj/-fenced) starts both nodes through it; reprotect cycles power the standby node off/on (the rig no longer assembles a standby; witness-return's restart is the node's own); rejoin-* keep the legacy assembly (start_legacy, parked delta rejoin). Gotchas: (1) '-object filter-bennu' on the command line fails (QEMU creates only its own filter types after the netdevs, system/vl.c object_create_early): the node adds it over QMP instead of patching the fork; (2) a supervisor started before the guest's firmware finished seeds the ACPI ROM block, which firmware writes later: 'x-bennu-cut: read-only RAM block /rom@etc/acpi/tables was written after it was shipped' (weather-data-down-kill, 1 of 1): hence boot-line; (3) the standby's later lives log into standby-<k>/, so rig readers resolve the current receiver log from the node log (poc::receiver_log), except the stale check, which wants the stale (first) life. Not converted: poc-c-production and the PoC oracle journeys (plants and oracle hooks through the rig's own start functions; start_resident/start_receiver/start_supervisor remain for them).

MPED review (186d8d2) blockers, how A answers them: (C3) role and term come from the lease at every role start; the supervisor now refuses to serve unless the witness's lease names it holder of its --term (holds_lease, exit 4 lost-lease before it touches QEMU); a booting primary's gate is added holding unless the lease names the node (only the planted ignore-lease start reaches that). The plant ignore-lease applies to the node's first role only. (C4) the receiver refuses a store holding an earlier receiver's records (batch-*, current; the RAM file on the same tmpfs is not a record); the RAM file is recreated all zero by the node per QEMU start, not by the receiver, because the parked delta rejoin keeps the old one on purpose. Rig-only couplings: Gate::attach's gate.log is written by the node now; create_new logs: each role logs into the first free <dir>/<name>-<k>; standby boot is the node's. Noted, not fixed (rig stand-ins, they do not block the agent on the rig): the witness names heartbeat senders by rig IPs (topology::node_at), heartbeats carry no node name or term; run_fence_agent waits for the rig's 'logged <node>' on stdin (the fence is the rig's stand-in; TASK-0011/0012). Gate: just e2e exit 0 at d7f905c (757 s wall, load 80-125); a first run at load 54-97 hit the 10 min selftest budget (exit 137) with every check it reached passing.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Node agent 'bennu-rig node --config FILE' (node.rs): role and term from the witness's lease, QEMU + gate + supervisor or resident standby + receiver, restart on resync (exit 3), demotion on a lost lease (exit 4), node log and status file; supervisor --check/--status and the lease-holder check; receiver refuses a used store. Every fence journey (incl. pocj-isolate and fence-partition) starts both nodes through it from rig-written configs. PoC oracle journeys (incl. poc-c-production) and the parked rejoin keep the rig's assembly. Merge 94fca94.
<!-- SECTION:FINAL_SUMMARY:END -->
