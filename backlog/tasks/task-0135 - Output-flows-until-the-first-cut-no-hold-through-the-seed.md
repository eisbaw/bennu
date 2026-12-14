---
id: TASK-0135
title: 'Output flows until the first cut: no hold through the seed'
status: To Do
assignee: []
created_date: '2026-12-14T22:18:48Z'
labels:
  - mvp
  - perf
  - fable-review
dependencies: []
priority: high
ordinal: 133000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-14 (code read; the eval note 'What the seed still costs' says the same). filter-bennu holds from the moment it is installed, and the rig installs it before the supervisor's live seed (poc.rs install_gate, rejoin.rs gate_install_queue before start_supervisor). So every reply waits for the whole seed plus the first cut's ack: 0.7-1.1 s for a guest that wrote 160 MB, and it grows with the RAM written over the link rate (a guess for scale: 8 GiB written over 1 Gbit is about a minute of held output) at first protection and at every re-protection after a failover. The hold buys nothing there: until generation 1 is committed nothing is promotable, and the guest was serving unprotected a moment earlier. Change: the queue passes frames until the session's first cut closes its epoch; from that cut on it holds as today. Needs an acceptance/ change first (the gate oracle must treat frames stamped before the first cut's close as unprotected, not early-frame).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 rejoin-full-m8192 and a first protection with --live-seed: the client's longest reply gap across the seed is within 2x the steady hold p99 of the same run (before: about the seed total), 3 runs, numbers in eval/comparison.md
- [ ] #2 Planted: the queue stays open one epoch too long (a frame of the epoch after the first cut leaves before its ack): early-frame, red then green
<!-- AC:END -->
