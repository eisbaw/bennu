---
id: TASK-0006
title: 'Acceptance harness: transaction client and survival checker'
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-13T03:20:23Z'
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
- [x] #1 Wire protocol, ID query, client-log and manifest formats documented in acceptance/ and round-trip tested
- [x] #2 Honest fake: PASS. Lossy fake: FAIL naming the missing ID. Resetting fake: FAIL naming the reset. Zero acks before kill or no-op kill: INVALID with reason
- [x] #3 IDs from a previous run (wrong nonce) are not counted as present
- [x] #4 Fixtures run in just test; the acceptance-commit lint rule rejects a mixed commit in a test
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Library crate remus-txn (std only): wire protocol v1 (length-prefixed binary, version byte, CRC-32), server store + serve loop, client loop, text formats (client log, manifest, rig log, query result, verdict) with parse/render, pure checker. 2. Binary remus-acc: client, query, check subcommands. 3. Loopback fakes (honest/lossy/resetting) as integration tests, rig evidence simulated. 4. just lint-acceptance-commit (HEAD or staged), sandbox variant prints that it is skipped; tested on a temp repo. 5. acceptance/: FORMATS.md + hand-written fixtures with expected verdict+reason, run by just test; separate commit.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: crates/workspace-anchor is a placeholder; delete it when the first real crate lands. The acceptance-commit lint rule needs git history, but checks.lint in nix flake check runs on a fresh 'git init' of the source (no history): make the rule a no-op-with-clear-reason there or keep it out of the sandboxed path, and test that it still bites under just lint.

Landed 0b6353d (acceptance/ only: FORMATS.md, README.md, fixtures/, fakes.expected) then ef2f97e (crates remus-wire, remus-harness, acceptance-commit-rule; Justfile; flake REMUS_NIX_SANDBOX). Gate: nix develop -c just e2e exit 0 before each commit; nix build .#checks.x86_64-linux.{lint,test} exit 0 (lint prints 'acceptance-commit-rule: NOT RUN' there).
Decisions: wire = u32 BE length | u8 version | u8 kind | body, kinds TXN/ACK/QUERY/RECORDS/ERROR, 16 MiB cap; ID = (nonce u64, seq u64); CRC-32/ISO-HDLC over nonce||seq||payload, recomputed by the server from stored bytes at query time. Server does not filter by nonce, the checker does. Evidence files are line-oriented text with '<magic> <version>' header and 'clock realtime'. Checker is pure over files (query result saved to a file), so replay is re-running check. INVALID reasons suppress FAIL rules; every violated rule of the winning class is reported. Verdict kind is derived from reasons, never stored separately.
Gotchas: (1) Justfile recipes run in the nix sandbox cannot use a shebang (no /usr/bin/env). (2) Merge commits would mix both sides against the first parent, so the rule skips them explicitly. (3) A mutation (K boundary off by one) survived the first fixture set; added one-ack-short-of-k. Also mutation-checked: nonce ignored -> stale fake fails; reset ignored -> resetting fake fails. (4) Test scratch dirs accumulate in target/tmp (cargo clean removes them). (5) Fixture rig/capture lines in fakes.rs are written by the test, not observed: fakes prove the checker and client, not the rig.
Rejected: a HELLO handshake (stateful; a version byte per frame is enough); acceptance/ as a cargo crate (workspace globs reject non-crate dirs and members outside it would mix commits); a separate clock-mismatch reason (v1 has one clock, parser rejects others).
Known gaps (FORMATS.md): checker trusts the rig's capture summary and query target; shared realtime clock assumed. Filed TASK-0027 (pre-commit hook; HEAD check is after the fact).

Reopened by orchestrator: deep gate (mped-architect) returned NO-GO to freeze; must-fixes pending (client-log order validation false PASS, query timing, emitted-after-kill per node, TESTING.md INVALID/FAIL). QA deep review pending.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Acceptance formats v1 in acceptance/FORMATS.md (wire protocol with per-run nonce + CRC-32, ID query, client log, rig manifest, rig log, query result, verdict and reason vocabulary, checker rules); remus-wire (guest-reusable server pieces), remus-harness (client/query/check/nonce, pure checker), acceptance-commit-rule lint. Proven by hand-written fixtures covering every reason code and by loopback fakes (honest PASS, lossy FAIL missing-id, resetting FAIL connection-reset, stale FAIL missing-id for previous-run IDs). Commits 0b6353d (acceptance only) and ef2f97e (code).
<!-- SECTION:FINAL_SUMMARY:END -->
