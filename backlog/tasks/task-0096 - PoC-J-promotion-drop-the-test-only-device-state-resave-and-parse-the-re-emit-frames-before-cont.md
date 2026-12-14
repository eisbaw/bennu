---
id: TASK-0096
title: >-
  PoC-J promotion: drop the test-only device-state resave and parse the re-emit
  frames before cont
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T00:38:54Z'
updated_date: '2026-12-14T12:09:58Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 95000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
In PoC-J runs the shipping-path promotion still saves the standby's device state back after the load (promote::load_and_cont, split resaved-t, about 8 ms on the rig) for a compare the production path does not run (no vmdesc), and after_promotion reads and parses the batch record only after announce (re-emitted about 8 ms after announced-t in a debug build). Both sit between the grant and the client's next reply. Skip the resave where no compare follows; read the frames between the grant and cont. Measure fault -> next reply before and after (eval-pocj-*).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 No device-state resave on the production promotion path; the compare journeys keep it
- [x] #2 Re-emit frames parsed before cont; fault -> re-emitted measured before and after
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
promote::load_and_cont takes an optional resave; the rig asks for it where promoted_dev_check or a crash point follows (!production, crash points), the detector via receive --resave yes; fence.rs journeys never. PoC-J re-emit prepared on a scoped thread from stop_acks (epoch = newest committed, checked equal to the activated one), sent right after cont. Measured (no busy loops, seeds 1-3): resave 7-13 -> 0 ms; cont->re-emitted 8-20 -> 1.4-3.1 ms; fault->re-emitted pocj-kv 108-120 -> 74-90, pocj-kv-1g-xlz4 91-94 -> 70-79; fused-kv kill->reply unchanged (216-230 vs 219-221, client RTO bound). Not measured under load ~100 (resave there ~40 ms).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Shipping-path promotion skips the device-state resave (compare journeys keep it); PoC-J re-emit parsed before cont in parallel with claim and promotion. fault->re-emitted 91-120 -> 70-90 ms on the rig; fused kill->reply unchanged (RTO-bound).
<!-- SECTION:FINAL_SUMMARY:END -->
