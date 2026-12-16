---
id: TASK-0179
title: cargo fmt --check red on master; rustfmt dumped core once
status: To Do
assignee: []
created_date: '2026-12-16T05:33:26Z'
labels:
  - hardening
dependencies: []
priority: low
ordinal: 175000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found while making clippy green (merge cd35c11). cargo fmt --all --check reports 299 'Diff in' hunks on master across bennu-guest, bennu-harness and bennu-rig (clippy is green). During one --check run rustfmt 1.99.1 (the flake's) dumped core (core file in the repo root, 06:08 2026-12-16; moved aside, not analysed). The owner asked not to run cargo fmt --all blindly: decide whether the hunks are a rustfmt config/version drift or real, fix in its own mechanical commit, and see whether the crash reproduces.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 cargo fmt --all --check exits 0 on master
- [ ] #2 the rustfmt crash reproduced and reported upstream, or shown not to recur
<!-- AC:END -->
