---
id: TASK-0060
title: >-
  Crash points not yet swept: kill in the x-remus-cut retry window, and
  standby-side kills
status: To Do
assignee: []
created_date: '2026-12-13T15:16:58Z'
updated_date: '2026-12-14T22:21:19Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
ordinal: 60000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0048. The sweep covers mid-cut (after a successful x-remus-cut), mid-transfer, after-commit, after-ack and mid-apply. Not covered: (1) a kill between a failed x-remus-cut (--plant fail-after-clear) and its retry in the same stopped window; expected generation is the old one, as mid-cut, but the hook does not fire there (mid-cut fires once the final attempt returned). Composing needs fail-after-clear's --victim/--epochs/--reference with a journey. (2) Kills of the receiver or standby QEMU (the PRD milestone-2 'kill the sender at every record boundary' is covered from the primary side only). (3) The crash runs copy the 128 MiB RAM file after redo (split-ram-snapshot-ms about 95-150 ms) and per cut (--keep-ram), which inflates their failover and hold numbers: do not read latency from crash-* runs.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0049: crash-* now pin --policy output, because the default output-bg cuts a quiet guest (crash-unreached would be reached). A kill mid-transfer of a background batch is a new point not yet swept (TASK-0064).

TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority high: kills of the receiver or standby QEMU are not swept at all, and the lab adds standby-host failure as a real case (PRD milestone 2 asks for kills at every record boundary). Also a kill mid-transfer of a background batch under the default output-bg.

COMPASS: the cut-retry window moved to TASK-0083; the standby-side kills go to TASK-0067's 'standby killed' case.

TASK-0083: the failed-cut retry path is now covered on the shipping path (poc-c-production: failed fused cut, unfused retry, promotion of that epoch). A kill between the failed cut and its retry is still not swept: TASK-0089 (parked). Standby-side kills stay with TASK-0067.

Fable backlog refinement 2026-12-14: archived. Split up by earlier work: the cut-retry window is TASK-0089, standby-side kills ran in the partition matrix (TASK-0067: fence-standby-killed), and point (3) is a reading note, not work. A kill mid-transfer of a background batch stays listed in TASK-0064.
<!-- SECTION:NOTES:END -->
