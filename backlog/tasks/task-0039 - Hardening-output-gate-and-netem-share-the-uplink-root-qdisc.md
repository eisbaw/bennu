---
id: TASK-0039
title: 'Hardening: output gate and netem share the uplink root qdisc'
status: To Do
assignee: []
created_date: '2026-12-13T07:21:16Z'
labels:
  - hardening
  - wave-1
dependencies: []
ordinal: 39000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Rig::gate_install puts sch_plug as the root qdisc of a node's 'up' veth; Rig::netem replaces the root qdisc of both veth ends of a link, so netem on primary-up silently removes the gate (or fails on change). Make the combination an error naming both, or stack them (netem on the switch-side end only, or plug as a child). Found in TASK-0023.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 netem on a gated uplink fails loudly or keeps the gate, shown by a rig check
<!-- AC:END -->
