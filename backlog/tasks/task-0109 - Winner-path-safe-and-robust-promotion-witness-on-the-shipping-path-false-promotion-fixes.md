---
id: TASK-0109
title: >-
  Winner path: safe and robust promotion (witness on the shipping path,
  false-promotion fixes)
status: To Do
assignee: []
created_date: '2026-12-14T04:38:22Z'
labels:
  - poc
  - wave-4
dependencies: []
ordinal: 108000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Developing the winning configuration (fused cut, PoC-J, witness+fence, xlz4 on non-local links, output-bg, PoC-F opt-in). Under host load the 50 ms detector false-promotes (12 of 39 PoC-F eval runs), and the shipping path still promotes without the witness (TASK-0092), so a false detection there can mean two servers. (1) Confirm or refute hyp H-174fae63: after a false self-promotion the standby still committed and acked the old primary's next batch (the detector appears to drop its apply lock when it returns). Fix it at the root if confirmed. (2) Put the witness and fence on the shipping path (TASK-0092), so a false detection costs availability (the live primary is fenced), never safety. (3) Make detection robust to load without giving up much failover time: heartbeats on their own unshaped path, not queued behind batches (TASK-0104); and/or require N consecutive misses or a timeout tied to recent heartbeat jitter. Measure the false-promotion rate under load against kill-to-next-reply.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 H-174fae63 assessed with evidence; if confirmed, a plant/journey shows the standby acking after a promotion attempt (red) and the fix (green)
- [ ] #2 The shipping journey (poc-c-production or equivalent) promotes through the witness and fence; a planted 'promote without grant' gives FAIL two-emitters or promoted-before-fence
- [ ] #3 False-promotion rate under heavy host load (a stress run at load around 100) measured before and after the detection change, together with kill -> next reply; recorded in eval/comparison.md
<!-- AC:END -->
