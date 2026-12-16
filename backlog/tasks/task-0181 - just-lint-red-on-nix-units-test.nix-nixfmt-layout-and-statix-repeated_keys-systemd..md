---
id: TASK-0181
title: >-
  just lint red on nix/units-test.nix: nixfmt layout and statix repeated_keys
  (systemd.*)
status: To Do
assignee: []
created_date: '2026-12-16T08:21:21Z'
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
- [ ] #1 just lint exits 0 on master
- [ ] #2 just units-test still passes
<!-- AC:END -->
