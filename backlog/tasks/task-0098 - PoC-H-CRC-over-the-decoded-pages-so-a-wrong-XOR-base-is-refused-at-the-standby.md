---
id: TASK-0098
title: >-
  PoC-H: CRC over the decoded pages, so a wrong XOR base is refused at the
  standby
status: Done
assignee: []
created_date: '2026-12-14T01:22:30Z'
updated_date: '2026-12-16T11:21:33Z'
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
- [x] #1 A planted wrong base is refused by the standby naming the batch, before its ack
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0075: pre-ship (--preship) is refused with xlz4/zlz4; composing needs pre-shipped pages XORed against the staged version, not the RAM file (TASK-0107).

Fable backlog refinement 2026-12-14: medium only if the MVP link is 1 Gbit or slower (xlz4 on): then a wrong base is silent and sticky. Low on a 10 Gbit link with raw pages.

Done (merge 57a6c60): an encoded batch's header ends in <raw-crc32c>, the CRC of the raw batch it decodes to (the sender's raw header crc, already computed); decode_pages compares it with the CRC its reseal computes anyway, so no extra pass over the pages. Refusal names batch, enc and parent, before the ack. poch-xor-base expects refused-pages (acceptance a2e7253): green 3/3, red with the check off (not-refused-2, all 12 batches committed); unit test a_wrong_xor_base_is_refused_after_decode red without the check. Cost, poch-production 3 runs each, master vs branch interleaved, load 10-14: receiver decode median 657-1143 us (master) vs 825-1069 us (branch), recv->ack mean 2.6-4.2 ms vs 3.8-5.1 ms; ranges overlap, no added work by construction. poch-xor-base stays in just parked, not e2e.

Correction to the recv->ack figures above (means are dominated by the first, large batch): recv->ack median 775-1260 us (master) vs 923-1188 us (branch), p90 1.0-3.1 ms vs 1.4-2.2 ms. 15-25 batches per run, so ranges, not a distribution.
<!-- SECTION:NOTES:END -->
