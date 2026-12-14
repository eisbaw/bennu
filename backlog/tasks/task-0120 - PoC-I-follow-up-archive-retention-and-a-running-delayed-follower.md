---
id: TASK-0120
title: 'PoC-I follow-up: archive retention and a running delayed follower'
status: To Do
assignee: []
created_date: '2026-12-14T06:42:11Z'
updated_date: '2026-12-14T22:21:00Z'
labels:
  - hardening
  - wave-5
dependencies: []
priority: low
ordinal: 119000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0078 measured the raw archive log growing 15 MB/s (txn) to 125 MB/s (RAM writer) of standby tmpfs, with no retention. Add a retention rule (compact to key-K every K records or at a byte budget, then drop the records behind the oldest cursor that needs them) and, if wanted, a delayed follower as a running process applying the log N epochs behind the head.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Archive memory stays bounded over a 2 minute writer run with retention on
- [ ] #2 A cursor older than the retention horizon is refused with a named error
<!-- AC:END -->
