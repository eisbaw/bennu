---
id: TASK-0021
title: 'PoC-B: resident paused standby via borrowed COLO receiver'
status: To Do
assignee: []
created_date: '2026-12-12T23:31:11Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0010
  - TASK-0019
ordinal: 21000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Patch our QEMU fork so the incoming side (COLO receiver path: colo_cache + buffered device blob, reset -> flush RAM -> load devices) loads each checkpoint but never starts vCPUs until a promote command. Primary side may keep COLO's stop-through-transfer for this PoC. Reuse PoC-A's gate, rig and checker. Goal: promotion from memory, incremental dirty pages after the first checkpoint, and a measured patch size.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker PASS on the local rig over repeated seeded runs; standby vCPUs provably never ran before promotion
- [ ] #2 Failure-to-next-reply and pause per cut measured and compared with PoC-A
- [ ] #3 Patch diffstat recorded; shortcuts listed and follow-ups filed
<!-- AC:END -->
