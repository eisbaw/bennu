---
id: TASK-0006
title: 'Acceptance harness: transaction client and survival checker'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-12T23:19:19Z'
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
TESTING.md 'Acceptance signal' and 'Verdicts'. Rust. Creates acceptance/ and owns the formats every later wave is judged by: the transaction wire protocol (ID with per-run nonce + checksum), the query the checker uses to ask the promoted guest which IDs it holds, the client log and the rig manifest fields the checker reads. PoCs are RAM-only (no disk, immutable initramfs root, records held in guest RAM), so survival is checked by querying the promoted guest, not by reading a disk image. Client holds one TCP connection, never reconnects, logs acks with timestamps. Checker returns PASS/FAIL/INVALID with a named reason and reports failure-to-next-reply latency. Proven against fake servers on loopback (no QEMU, no rig). Adds the just lint rule rejecting commits that mix acceptance/ with other paths.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Wire protocol, ID query, client-log and manifest formats documented in acceptance/ and round-trip tested
- [ ] #2 Honest fake: PASS. Lossy fake: FAIL naming the missing ID. Resetting fake: FAIL naming the reset. Zero acks before kill or no-op kill: INVALID with reason
- [ ] #3 IDs from a previous run (wrong nonce) are not counted as present
- [ ] #4 Fixtures run in just test; the acceptance-commit lint rule rejects a mixed commit in a test
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: crates/workspace-anchor is a placeholder; delete it when the first real crate lands. The acceptance-commit lint rule needs git history, but checks.lint in nix flake check runs on a fresh 'git init' of the source (no history): make the rule a no-op-with-clear-reason there or keep it out of the sandboxed path, and test that it still bites under just lint.
<!-- SECTION:NOTES:END -->
