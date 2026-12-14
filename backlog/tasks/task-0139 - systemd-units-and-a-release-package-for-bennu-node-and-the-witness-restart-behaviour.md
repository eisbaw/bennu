---
id: TASK-0139
title: >-
  systemd units and a release package for bennu-node and the witness; restart
  behaviour
status: To Do
assignee: []
created_date: '2026-12-14T22:18:56Z'
updated_date: '2026-12-14T22:19:56Z'
labels:
  - mvp
dependencies:
  - TASK-0137
priority: medium
ordinal: 137000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deployment form of the node entry point: a Nix package of release-built binaries plus the fork's QEMU closure (PRD: lab hosts get QEMU by nix copy), systemd units for bennu-node, the witness and the fence agent (Restart=on-failure, the heartbeat thread's scheduling class set in the unit, see TASK-0110), config under /etc/bennu. Decide and test what a restart means, since the daemons hold session state: receiver or standby QEMU restarted -> the standby rejoins by a new seed; supervisor restarted under a live QEMU -> new session on the same QEMU (TASK-0134), output held meanwhile only as long as that takes; witness restarted -> lease read back (TASK-0094). Units are checked by systemd-analyze verify in just lint; no NixOS module unless the lab hosts run NixOS.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 On the rig (processes killed, restarted by the same command line the unit runs): kill -9 of the supervisor with QEMU alive, and of the receiver, each ends re-protected without operator action; the client connection survives and a failover afterwards passes the checker
- [ ] #2 nix build of the package gives release binaries; the units pass systemd-analyze verify
<!-- AC:END -->
