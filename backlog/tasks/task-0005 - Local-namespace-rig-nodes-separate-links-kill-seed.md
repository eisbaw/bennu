---
id: TASK-0005
title: 'Local namespace rig: nodes, separate links, kill, seed'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0001
ordinal: 5000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD 'Two rigs' local rig. Create primary, standby, witness and client network namespaces with separate replication, client and witness links; cut/restore each link, add netem delay/loss, kill a node. All actions driven by a seed and scriptable. Find out whether this works unprivileged (user namespaces) or needs root, and document which.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Rig up/down is idempotent and leaves no namespaces or links behind
- [ ] #2 Cutting one link leaves the other two working (verified by ping/traffic, not by inspecting config)
- [ ] #3 Same seed produces the same fault schedule (logged and compared)
- [ ] #4 Privilege requirement documented in the Justfile recipe comment
<!-- AC:END -->
