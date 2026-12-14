---
id: TASK-0118
title: Anti-entropy scrub of cold pages, primary vs standby hashes at the same epoch
status: To Do
assignee: []
created_date: '2026-12-14T06:25:37Z'
updated_date: '2026-12-14T22:20:59Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
priority: low
ordinal: 117000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). In the background the primary hashes page ranges and discards results whose page shows dirty at the next cut; the standby hashes the same ranges at the same epoch and compares. Catches silent divergence per-batch CRCs cannot see (a missed dirty bit, a wrong XOR base that stays wrong under later deltas). Detect only; repair is re-ship or re-seed. Risk: a race gives false alarms, worse than no scrub.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Existing plants (missed write, poch-xor-base) are detected; time to detection recorded
- [ ] #2 Zero false mismatches over the stress runs
<!-- AC:END -->
