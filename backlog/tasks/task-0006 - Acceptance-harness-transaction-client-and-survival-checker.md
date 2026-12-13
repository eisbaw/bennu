---
id: TASK-0006
title: 'Acceptance harness: transaction client and survival checker'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-13T04:57:17Z'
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

Deep-gate fix batch (formats v2), merged with --no-ff: branch task-0006-formats-v2 = 567452f (acceptance only, red alone), 0152a39 (TESTING.md + PRD decision 11, docs only), 241bd64 (code); merge adbf310 on master. Gate: just e2e exit 0 on the full working tree and again on the pending merge before the merge commit (rule's staged check judged the pending merge via --cc: ok); nix build .#checks.{lint,test} exit 0 on the merge.
Item 6 decision: header lines count, payload-bytes, interval-ns, reply-timeout-ns added (payloads regenerable; also enables done-all-acked and the MAX_RECORDS check).
Consistency rules report a stable rule id in the detail ('<rule> line <n>: ...') under codes client-log-inconsistent / rig-log-inconsistent, reported alone. Two kills of the primary: INVALID (unique-per-key).
Mutants killed: client accepting any ACK (misack-seq/misack-checksum fakes), staged diff without --no-renames (staged move test), merge treated as --root (evil merge test), acks-before-kill with '<' (ack-at-kill-instant), query-too-early dropping the client-end bound, primary emitted threshold.
Gotchas: perl in-place edits with '|' delimiters mangled code twice (caught by review/compile); the build dir lock is shared with other projects' cargo runs, so test runs can stall for minutes.
Filed TASK-0030..0033 (hardening). TASK-0028 absorbed and closed. Left In Progress for the orchestrator's deep gate.

Round 3 (branch task-0006-formats-v2b, not merged; worktree): 3fb46a0 acceptance, 127ef9f code. Commit rule also judges each non-merge commit a merge brings in (HEAD^1..HEAD; pending: HEAD..MERGE_HEAD). New INVALID ack-before-reply-frame; rig log rule reply-counted; after-ack must equal K (the rig already kills on seq K: scenarios.rs takes p.acks[K-1] and seqs are contiguous from 1); capture-too-early covers first-reply-after-kill; query duplicates (same checksum bad-evidence, differing checksum-mismatch, sorted); query 'clock realtime' line without a version bump (no artifacts existed). Mutants killed: K tie, trigger tie, reply tie, ack-before-frame, query start == end, reply-counted, unsorted duplicate checksums, after-ack != K. Gotcha: in a worktree the flake needs qemu/ to be a git repo once the tree is dirty; a 'git clone --shared' of the main qemu at the recorded commit works without touching shared .git/config.

Deep gate: round 2 NO-GO (QA + MPED), round 3 QA GO for freezing formats v2 (82 tests, 58 fixtures, 65/74 mutants killed; survivors then pinned by 7 fixtures). Merged as 3526e09 (branch rebased onto TASK-0004 + ids_cli clock-line fix). Orchestrator ran e2e on the merged tree: exit 0, 104 tests ok, selftest 11 checks. Remaining findings filed as TASK-0035. PRD decision 11 (--no-ff workflow) needs owner sign-off: it lets branch commits fail tests.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Acceptance harness with formats v2 frozen: wire protocol, client, ID query, checker with client/rig-log consistency rules, tie rules, reply-counted, ack-before-reply-frame; commit rule judges every commit a merge brings in. Deep-gated over three rounds.
<!-- SECTION:FINAL_SUMMARY:END -->
