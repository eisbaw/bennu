---
id: TASK-0019
title: 'PoC: checkpoint failover between two local QEMUs'
status: To Do
assignee: []
created_date: '2026-12-12T22:53:16Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0008
  - TASK-0018
  - TASK-0016
ordinal: 19000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Rough proof of concept of the PRD approach (not prior art adopted wholesale; prior art only for tricks): a paused standby QEMU on the local rig receives checkpoints from the running primary, outbound packets are held until the standby ACKs, and on primary kill the standby is promoted and serves the same client connection. Start with PRD stage 1 (full checkpoint) or whatever the spikes showed is the cheapest correct path; record the choice and why. Rough is fine; correctness against the acceptance checker is not optional. Cut policy is pluggable so the bandwidth task can compare policies. Tentative findings go to hyp.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker verdict PASS on the local rig for a kill after K acks, reproduced over repeated seeded runs (count recorded)
- [ ] #2 Planted bug 'release reply before standby ACK' yields FAIL naming the lost ID
- [ ] #3 Cut policy is a parameter; at least the periodic policy works
- [ ] #4 Known shortcuts and limits listed in task notes; confirmed follow-ups filed as tasks
<!-- AC:END -->
