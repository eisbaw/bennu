---
id: TASK-0001
title: Flake dev shell and Justfile skeleton
status: To Do
assignee: []
created_date: '2026-12-12T22:35:02Z'
labels:
  - infra
  - wave-1
dependencies: []
priority: high
ordinal: 1000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Foundation for all other work (PRD Decision 4). flake.nix/flake.lock with a dev shell containing just, backlog, hyp (flake input github:eisbaw/hyp), QEMU build deps and test tooling. Justfile with commented recipes lint/test/e2e that run whatever exists so far and exit non-zero on failure.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 nix develop -c just --list shows commented recipes lint, test, e2e
- [ ] #2 nix develop -c hyp --help and backlog --version work from the pinned flake
- [ ] #3 just e2e exits non-zero when a deliberately failing check is added (gate bites)
- [ ] #4 shellHook prints nothing beyond what is needed
<!-- AC:END -->
