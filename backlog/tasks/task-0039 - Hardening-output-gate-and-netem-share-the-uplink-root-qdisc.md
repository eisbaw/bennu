---
id: TASK-0039
title: 'Hardening: output gate and netem share the uplink root qdisc'
status: Done
assignee: []
created_date: '2026-12-13T07:21:16Z'
updated_date: '2026-12-13T17:53:49Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): obsolete. The output gate is no longer sch_plug as the uplink root qdisc for the fork cut: filter-remus in QEMU gates every fork-cut run (decision 14, d9a878d), sch_plug stays on the uplink to observe. Rig::netem is only ever applied to primary-repl (poc.rs repl_netem), never to an uplink, so the collision cannot occur in any scenario.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as obsolete: The output gate is no longer sch_plug as the uplink root qdisc for the fork cut: filter-remus in QEMU gates every fork-cut run (decision 14, d9a878d), sch_plug stays on the uplink to observe. Rig::netem is only ever applied to primary-repl (poc.rs repl_netem), never to an uplink, so the collision cannot occur in any scenario.
<!-- SECTION:FINAL_SUMMARY:END -->
