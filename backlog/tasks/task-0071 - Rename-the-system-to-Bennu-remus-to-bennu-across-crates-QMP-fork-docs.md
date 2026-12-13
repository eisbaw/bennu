---
id: TASK-0071
title: 'Rename the system to Bennu: remus-* to bennu-* across crates, QMP, fork, docs'
status: To Do
assignee: []
created_date: '2026-12-13T19:11:22Z'
updated_date: '2026-12-13T19:43:43Z'
labels:
  - infra
  - wave-3
dependencies:
  - TASK-0065
ordinal: 71000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner decision 2026-12-13: the system is called Bennu. Mechanical rename, done between TASK-0065 and TASK-0066 rather than in the middle of a PoC: the crates (remus-rig, remus-harness, remus-guest, ...), the binaries, the QMP surface (x-remus-cut, x-remus-release, x-remus-queue, X_REMUS_OUTPUT_HELD, filter-remus), the qemu fork branch name, Justfile recipes, docs, acceptance formats and fixtures that embed names, and the qemu-patches export. Keep 'Remus' in the PRD only as the citation for where the idea comes from (the Xen paper). Acceptance formats change: an acceptance-only commit first, then a --no-ff merge (decision 11). Re-export qemu-patches/. The local directory ~/topics/remus may stay; say so in CLAUDE.md if it does.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 No remaining remus identifiers outside the PRD's citation and the git history (a grep recipe in the task notes shows it)
- [ ] #2 nix develop -c just e2e passes with every journey verdict unchanged; just qemu-nix builds the renamed fork
- [ ] #3 qemu-patches/ re-exported from the renamed fork branch
- [ ] #4 Clean-checkout build fixed: .gitmodules no longer resolves ./qemu against the GitLab origin (which has no qemu repo). Point it at the qemu-bennu fork (../qemu-bennu.git) or an equivalent, and nix develop + just e2e work on a clean clone of bennu (shown); fork commits must be pushed before the superproject records them, stated in CLAUDE.md
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Orchestrator: from TASK-0065, nix develop fails on a clean checkout because Nix resolves ./qemu against the new GitLab origin. Gate-breaking; fix it in this task.
<!-- SECTION:NOTES:END -->
