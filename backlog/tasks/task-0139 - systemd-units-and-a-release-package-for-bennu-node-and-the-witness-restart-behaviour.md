---
id: TASK-0139
title: >-
  systemd units and a release package for bennu-node and the witness; restart
  behaviour
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:18:56Z'
updated_date: '2026-12-16T04:12:35Z'
labels:
  - mvp
dependencies:
  - TASK-0137
priority: high
ordinal: 137000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deployment form of the node entry point: a Nix package of release-built binaries plus the fork's QEMU closure (PRD: lab hosts get QEMU by nix copy), systemd units for bennu-node, the witness and the fence agent (Restart=on-failure, the heartbeat thread's scheduling class set in the unit, see TASK-0110), config under /etc/bennu. Decide and test what a restart means, since the daemons hold session state: receiver or standby QEMU restarted -> the standby rejoins by a new seed; supervisor restarted under a live QEMU -> new session on the same QEMU (TASK-0134), output held meanwhile only as long as that takes; witness restarted -> lease read back (TASK-0094). Units are checked by systemd-analyze verify in just lint; no NixOS module unless the lab hosts run NixOS.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 On the rig (processes killed, restarted by the same command line the unit runs): kill -9 of the supervisor with QEMU alive, and of the receiver, each ends re-protected without operator action; the client connection survives and a failover afterwards passes the checker
- [x] #2 nix build of the package gives release binaries; the units pass systemd-analyze verify
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Shipping binary bennu (cli.rs split, rig-only dispatch kept out); cargo feature plants (default) gating every plant read with crate::PLANTS; fork meson option bennu_plants (QAPI conditional members, boxed args); nix/bennu.nix package + units; release-check (fingerprints absent in shipping, present in rig builds, systemd-analyze verify); NixOS units-test; failover-cycles-supervisor journey for AC1 supervisor half (receiver half: reprotect-receiver-killed).
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
COMPASS review 2026-12-16 (549de2d). Include TASK-0162 (no plants in the release build) and rename the shipping entry point (bennu-rig node is a rig name on the production path; POLA). Goal: lab day one is nix copy and nothing else.

Built in 785d634 (+ default-run fix). Shipping binary 'bennu' (node, witness, supervise, receive, claim) beside 'bennu-rig'; both thin mains over cli.rs, the shipping main dispatches only its own subcommands so it links none of the rig. .#bennu: release (fat LTO) bennu, plant-free QEMU, units bennu-node (Restart=on-failure, RestartSec=5, KillMode=control-group) and bennu-witness (EnvironmentFile /etc/bennu/witness.env, StateDirectory=bennu). Closure ~415 MiB (QEMU 345 MiB; TASK-0178). Restart decision (KISS): a killed role ends the node, which stops its QEMU; systemd restarts it. A supervisor kill is a primary failure: the witness cannot tell it from a dead primary, so the standby takes over (silent bound) and the node comes back a standby once its fence is lifted (a rebooting fence; the rig lifts it). No in-place supervisor restart on a live QEMU: it would have to heartbeat again within the 50 ms holder timeout. RestartSec 5 s > failover so a restarted node finds the lease moved; not a guarantee (TASK-0176, high). AC1: failover-cycles-supervisor (new, in just reprotect) 1 run load ~120: 2 rounds PASS, kill->promoted 315/289 ms (silent bound; no qemu-gone notice when the supervisor itself dies), back->listening 1.1-1.3 s, listening->reprotected 0.41-0.47 s, promoted->reprotected 6.3-6.5 s (5 s of it RestartSec). Receiver half: reprotect-receiver-killed 1 run PASS (cycle 2: listening->reprotected 109 ms). AC2: nix build .#bennu gives release binaries; systemd-analyze verify in just release-check (not in just lint: verify needs the built ExecStart paths, which the lint sandbox has not). just units-test (NixOS VM): both units start, kill -9 of node and of witness restarted by systemd, witness serves its lease after the restart, stop ends QEMU; it caught the node requiring its tmpfs store to exist (fixed: the node makes store and RAM-file parent). Not done: fence-agent unit (no real fence yet, TASK-0011), heartbeat scheduling class (TASK-0177). Gate: just e2e exit 0, wall 204 s, load 33->23 (1-min).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Shipping package .#bennu: 'bennu' binary without plants, plant-free QEMU, bennu-node/bennu-witness units; restart semantics = node ends on a killed role, systemd restarts it after 5 s, it rejoins as standby; proven by failover-cycles-supervisor, reprotect-receiver-killed, release-check and a NixOS units test.
<!-- SECTION:FINAL_SUMMARY:END -->
