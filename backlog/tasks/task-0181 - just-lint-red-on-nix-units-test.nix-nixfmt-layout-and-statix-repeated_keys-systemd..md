---
id: TASK-0181
title: >-
  just lint red on nix/units-test.nix: nixfmt layout and statix repeated_keys
  (systemd.*)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-16T08:21:21Z'
updated_date: '2026-12-16T08:52:35Z'
labels:
  - hardening
dependencies: []
ordinal: 177000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by TASK-0179. With cargo fmt green, just lint stops at its first line: nixfmt --check reports nix/units-test.nix not formatted (the concatMap of -qmp sockets), and statix check reports repeated_keys for systemd.packages / systemd.services.* (suggests one systemd = { ... } set). Both predate TASK-0177 (present at 785d634). Fix both in one commit and re-run just units-test.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 just lint exits 0 on master
- [x] #2 just units-test still passes
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Run nixfmt on nix/units-test.nix, merge repeated systemd.* keys into one systemd set, then fix whatever else just lint reports, mechanically. Gate: just lint, just units-test, just e2e.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
nixfmt on nix/units-test.nix (the concatMap layout) and the systemd.* keys merged into one systemd = { ... } set (statix repeated_keys). Nothing else in just lint was red: each step run on its own gave exit 0 for deadnix, shellcheck, just --fmt, cargo fmt, clippy -D warnings, acceptance-commit-rule, checkpatch (4 warnings, 0 errors). just lint exit 0 (36 s, load ~78); just units-test exit 0 (VM test 77 s, load ~90). Gate: first e2e red on an unrelated rig race (TASK-0182: partition-old-primary-returns reads vm-primary/emit.pcap after the old primary's node moved it to vm-primary-old; exit 1, 279 s, load 115); re-run exit 0, 224 s, load 36->11.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
just lint green: nixfmt layout and one systemd set in nix/units-test.nix; units-test still passes. Unrelated e2e race filed as TASK-0182.
<!-- SECTION:FINAL_SUMMARY:END -->
