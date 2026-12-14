---
id: TASK-0104
title: >-
  Shaped link realism: heartbeats share the replication FIFO; journal mirror
  unshaped
status: To Do
assignee: []
created_date: '2026-12-14T02:21:26Z'
updated_date: '2026-12-14T22:21:04Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 103000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0101. Heartbeats ride the replication link, so on a rate-limited FIFO they queue behind a batch (writer: 4.5 MB is 36 ms at 1 Gbit against a 50 ms detection timeout); three writer runs did not false-promote. A real deployment needs a priority queue or its own path for heartbeats; measure the false-promotion margin. The PoC-J journal mirror runs on its own unshaped link on the rig, so client frames do not pay the shaped link's cost.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0075: pre-ship rounds below the cliff (tau 5-10 ms) on -1g pushed kill-to-promoted past the 250 ms bound (289, 340 ms) and at load ~95 caused false promotions; heartbeats share the FIFO with pre-ship messages too.

forward-carried from TASK-0109: heartbeats now ride their own prio band on every shaped link (Rig::shape, rig::shape_batch: UDP to topology::HEARTBEAT_PORT, netem delay only, dequeued before the rate-limited band). Probed: 2 ms instead of 1589 ms behind 195 KB at 1 Mbit. Not done: the journal mirror part (it stays unshaped), and Rig::delay_from_node (PoC-G) still delays heartbeats with the batches (constant, so no jitter). Margin under load: eval/comparison.md TASK-0109 section.

Fable backlog refinement 2026-12-14: low: TASK-0109 gave heartbeats their own band on the rig's shaped links. On real hosts the same is a DSCP mark plus a prio qdisc on the replication NIC, set up by the node entry point (TASK-0137) if the link is rate-limited.
<!-- SECTION:NOTES:END -->
