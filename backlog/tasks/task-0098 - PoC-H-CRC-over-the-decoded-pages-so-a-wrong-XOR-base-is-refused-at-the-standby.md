---
id: TASK-0098
title: >-
  PoC-H: CRC over the decoded pages, so a wrong XOR base is refused at the
  standby
status: To Do
assignee: []
created_date: '2026-12-14T01:22:30Z'
updated_date: '2026-12-14T22:21:04Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: medium
ordinal: 97000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Under --pages xlz4 the batch CRC covers the encoded bytes, so a delta against a base the standby does not hold decodes silently to a wrong page; only the full-state oracle names it (poch-xor-base). And the error is sticky: later deltas apply on top of the wrong page. Carry a CRC-32C of the raw page data in the header (as dev-crc does for the device state) and refuse the batch on mismatch. From TASK-0077.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A planted wrong base is refused by the standby naming the batch, before its ack
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0075: pre-ship (--preship) is refused with xlz4/zlz4; composing needs pre-shipped pages XORed against the staged version, not the RAM file (TASK-0107).

Fable backlog refinement 2026-12-14: medium only if the MVP link is 1 Gbit or slower (xlz4 on): then a wrong base is silent and sticky. Low on a 10 Gbit link with raw pages.
<!-- SECTION:NOTES:END -->
