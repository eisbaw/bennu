---
id: TASK-0001
title: Flake dev shell and Justfile skeleton
status: To Do
assignee: []
created_date: '2026-12-12T22:35:02Z'
updated_date: '2026-12-12T22:41:20Z'
labels:
  - infra
  - wave-1
dependencies: []
priority: high
ordinal: 1000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Foundation for all other work (PRD Decisions 4 and 7). flake.nix/flake.lock with a dev shell containing just, backlog (pinned), hyp (flake input github:eisbaw/hyp; try nixpkgs follows, drop it if hyp's build breaks), the Rust toolchain and test tooling. QEMU build deps belong to TASK-0003. Justfile with commented recipes: lint (nixfmt/deadnix/statix, shellcheck, cargo fmt/clippy), test, and e2e which depends on lint and test. Minimum Nix version 2.27 (self.submodules) stated in the flake or README.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 nix develop -c just --list shows commented recipes lint, test, e2e; e2e runs lint and test first
- [ ] #2 nix develop -c hyp --help, backlog --version and cargo --version work from the pinned flake
- [ ] #3 just e2e fails with the specific planted reason when a deliberately failing check is added, then passes when it is removed
- [ ] #4 shellHook prints nothing
- [ ] #5 nix flake check runs lint and unit tests only
<!-- AC:END -->
