---
id: TASK-0003
title: QEMU submodule built by the flake
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0001
ordinal: 3000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD Decision 5. Add QEMU as a git submodule on a project branch off a pinned upstream release; the flake builds the x86_64-softmmu QEMU from that exact commit. Where the fork is hosted is not decided: start with upstream as remote and a local branch; publishing a fork needs the owner's approval.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 nix build of QEMU uses the submodule commit; a trivial local QEMU change shows up in the built binary's output (e.g. version string)
- [ ] #2 Build fails with a clear error if the submodule is missing or uninitialised (flakes-vs-submodules pitfall)
- [ ] #3 Pinned upstream revision recorded in PRD Decision 3
<!-- AC:END -->
