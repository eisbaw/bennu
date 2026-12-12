---
id: TASK-0006
title: 'Acceptance harness: transaction client and survival checker'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-12T22:42:29Z'
labels:
  - infra
  - wave-1
  - irreversible
dependencies:
  - TASK-0001
ordinal: 6000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TESTING.md 'Acceptance signal' and 'Verdicts'. Rust. Creates acceptance/ and owns the formats every later wave is judged by: the on-disk transaction record (ID with per-run nonce + checksum, append-only raw log), the client log and the rig manifest fields the checker reads. Client holds one TCP connection, never reconnects, logs acks with timestamps. Checker returns PASS/FAIL/INVALID with a named reason and reports failure-to-next-reply latency. Proven against fake servers on loopback (no QEMU, no rig). Adds the just lint rule rejecting commits that mix acceptance/ with other paths.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Record, client-log and manifest formats documented in acceptance/ and round-trip tested
- [ ] #2 Honest fake: PASS. Lossy fake: FAIL naming the missing ID. Resetting fake: FAIL naming the reset. Zero acks before kill or no-op kill: INVALID with reason
- [ ] #3 IDs from a previous run (wrong nonce) are not counted as present
- [ ] #4 Fixtures run in just test; the acceptance-commit lint rule rejects a mixed commit in a test
<!-- AC:END -->
