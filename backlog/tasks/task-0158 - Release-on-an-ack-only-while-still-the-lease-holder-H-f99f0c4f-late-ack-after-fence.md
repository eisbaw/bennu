---
id: TASK-0158
title: >-
  Release on an ack only while still the lease holder (H-f99f0c4f: late ack
  after fence)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T06:45:07Z'
updated_date: '2026-12-15T19:02:12Z'
labels:
  - safety
dependencies: []
priority: high
ordinal: 155000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. An ack carries no proof the primary still holds the lease. An ack delayed across a fence that is later lifted makes the old primary release after the standby promoted (two-emitters, seen twice in e2e as partition-old-primary-returns, hyp H-f99f0c4f). Holder status is read before the wait, not after. Any unfence (rejoin needs one) makes this real. Fix: before releasing on an ack that waited longer than the holder timeout, check the lease (holder is me, term is mine); otherwise hold.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 partition-old-primary-returns 10 runs: no two-emitters; a planted 'release on any ack' reproduces two-emitters with a delayed ack, red then green
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
After an ack that waited longer than witness::HOLDER_TIMEOUT since the batch was handed to the socket, read the witness's lease before releasing: holder me and term mine -> release; another holder or term -> exit lost-lease (4); witness unreachable -> hold and ask again. Plant release-on-any-ack skips the check. Journey: the delayed ack of fence-delayed-ack plus the fenced old primary's links restored after the promotion, before the ack arrives (supervisor with a long --unprotected-after so the sole claim cannot catch it first): green PASS, plant FAIL two-emitters. partition-old-primary-returns x10.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed (merge 42a9860; gate exit 0, 520 s). still_holder(): before a release whose batch was encoded more than witness::HOLDER_TIMEOUT ago, read the lease: mine -> release (lease-checked), other -> lost-lease exit 4 (lease-lost), no answer -> hold, retry every --unprotected-after (lease-failed). partition-old-primary-returns: PASS 10/10 (seeds 1-10, load 10-12) + 1 at load 60 + gate. partition-old-primary-returns-late-ack (fence-delayed-ack's 1.5 s delay, fence lifted after promotion, unprotected-after 6000): PASS 4/4 with 'lease-lost epoch E acked-ms ~1502', nothing released; plant -any (release-on-any-ack): FAIL two-emitters outcome-mismatch 4/4 (red then green). fence-delayed-ack/-no-fence now run with release-on-any-ack to judge the fence alone. H-f99f0c4f assessed supported 0.8 (evidence E-c74ac29f). Limits: a release faster than 50 ms rests on the fence alone; while the witness is unreachable a slow ack (e.g. every seed) holds output until it answers; --inflight>1 and delta capture release unchecked; the 10 plain runs were at load 10-12, not the 60+ of the original sightings.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Release on an ack slower than the holder timeout only after reading the lease; lost lease -> exit 4. Late-ack journey PASS, its plant two-emitters.
<!-- SECTION:FINAL_SUMMARY:END -->
