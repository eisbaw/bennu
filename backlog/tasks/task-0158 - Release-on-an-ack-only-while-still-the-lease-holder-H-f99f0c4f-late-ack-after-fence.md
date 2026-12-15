---
id: TASK-0158
title: >-
  Release on an ack only while still the lease holder (H-f99f0c4f: late ack
  after fence)
status: To Do
assignee: []
created_date: '2026-12-15T06:45:07Z'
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
- [ ] #1 partition-old-primary-returns 10 runs: no two-emitters; a planted 'release on any ack' reproduces two-emitters with a delayed ack, red then green
<!-- AC:END -->
