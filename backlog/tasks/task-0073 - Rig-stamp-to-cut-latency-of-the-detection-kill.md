---
id: TASK-0073
title: 'Rig: stamp-to-cut latency of the detection kill'
status: To Do
assignee: []
created_date: '2026-12-13T19:23:40Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
ordinal: 73000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
kill_node_frozen stamps the kill, then cuts the links with a spawned tc batch in the switch namespace: 13-73 ms on a loaded host (TASK-0065 runs). Heartbeats run until the cut, so kill -> detected is inflated by that gap (conservative, but it eats the liveness margin: 226 of 250 ms in one run). Options: a pre-opened netlink socket for the cut, or measure detection also from link-down.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 kill -> link-down of the detection kill is reported and under 5 ms p50 on an idle host
<!-- AC:END -->
