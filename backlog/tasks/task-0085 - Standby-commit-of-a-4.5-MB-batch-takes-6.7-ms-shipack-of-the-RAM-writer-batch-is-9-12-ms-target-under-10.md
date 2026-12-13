---
id: TASK-0085
title: >-
  Standby commit of a 4.5 MB batch takes 6.7 ms; ship+ack of the RAM-writer
  batch is 9-12 ms, target under 10
status: Done
assignee: []
created_date: '2026-12-13T21:23:52Z'
updated_date: '2026-12-13T21:53:23Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 85000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0080 after-run (target/poc-policies/t80-after2, load 15-17): ship+ack p50 11.8 ms for the writer's 4.5 MB batches (8.9-11.0 ms in an earlier after-run). Receiver stamps: header -> payload received 4.8-5.0 ms (about 900 MB/s over the veth, into a freshly zeroed Vec), received -> committed 6.6-6.8 ms (CRC-32C, rebuild, a new 4.5 MB tmpfs file written whole, fsync, rename, dir fsync), committed -> ack 2 us. Suspects: page allocation of a new tmpfs file per batch, zeroing of the receive buffer, the debug build of bennu-rig (only bennu-wire is opt-level 3). Measure each before changing.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Split of received -> committed measured per step
- [ ] #2 ship+ack p50 of the writer batch under 10 ms on the same recipe, or the floor named
<!-- AC:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Closed as merged into TASK-0082 (pipeline speed floor, parked; COMPASS).
<!-- SECTION:FINAL_SUMMARY:END -->
