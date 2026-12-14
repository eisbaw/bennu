---
id: TASK-0073
title: 'Rig: stamp-to-cut latency of the detection kill'
status: To Do
assignee: []
created_date: '2026-12-13T19:23:40Z'
updated_date: '2026-12-14T23:28:06Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
priority: low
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0109: at load ~100 a fence run's 'link-down after-ack' was stamped 125 ms after ack K, after the standby had detected and the fence agent had logged its own fence: INVALID kill-trigger-mismatch (eval-pocj-kv-1g-xlz4 seed 3, target/eval/stress-20261214T061145/after). In one kill run the cut came 650 ms after the kill stamp at load 155, failing the 250 ms liveness bound.

forward-carried from TASK-0072: in fused eval cells the rig freezes QEMU before its late link cut; with the progress check the standby can now detect the frozen QEMU (cause qemu-stalled, ~200 ms) before the cut lands, which is a true detection but makes kill -> detected depend on which comes first.

Fable backlog refinement 2 (2026-12-15): the same spawned-tc cost sits in Rig::weather (two batches per step, stamped after both): TASK-0153 AC 2 moves weather steps to one stamped call. If that uses the pre-opened netlink socket, reuse it here for the detection kill's cut and close both.
<!-- SECTION:NOTES:END -->
