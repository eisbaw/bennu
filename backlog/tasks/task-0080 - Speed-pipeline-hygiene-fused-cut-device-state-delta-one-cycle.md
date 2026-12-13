---
id: TASK-0080
title: 'Speed: pipeline hygiene, fused cut, device-state delta (one cycle)'
status: To Do
assignee: []
created_date: '2026-12-13T20:42:25Z'
labels:
  - poc
  - wave-4
dependencies:
  - TASK-0071
ordinal: 80000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From the Fable review (2026-12-13): the ship/apply pipeline is our own bottleneck, not the design. Do these together, then re-measure the baseline every later PoC uses. (a) Hardware CRC32C or xxh3 in place of the byte-at-a-time table CRC (bennu-wire crc32.rs, on both sender and receiver). (b) x-bennu-cut writes the batch in one vectored write or a memfd buffer, not one write() per page and per index. (c) The standby stages in memory and ACKs on a committed redo record, applying to the RAM file afterwards. Redo at promotion already exists and is crash-tested; record the changed ACK meaning in PRD decision 2. (d) One fused QMP command doing stop, save, sync, copy, epoch close and resume, which replaces three round trips; profile the device save per device with vmstate tracepoints and cut what is cheap (e.g. skip vmdesc JSON except in oracle runs). (e) Device-state delta: XOR against the previous blob, zero runs, raw fallback when lengths differ. Owner: move fast, tentative design.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Measured before and after on the txn and RAM-writer workloads (a few runs each, same host load noted): pause, hold, ship+ack time, bytes per cut. Targets (falsifiable): ship+ack of a 4.6 MB batch under 10 ms; txn pause p50 at most 5 ms
- [ ] #2 Planted 'ACK before the redo record is whole', with a kill there, gives a named failure; planted wrong device-delta base is caught by the device-state compare; both shown red then green
- [ ] #3 All existing journeys, plants and the crash sweep keep their verdicts
<!-- AC:END -->
