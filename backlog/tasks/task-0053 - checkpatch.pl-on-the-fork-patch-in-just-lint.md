---
id: TASK-0053
title: checkpatch.pl on the fork patch in just lint
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:39:00Z'
updated_date: '2026-12-13T13:31:05Z'
labels:
  - infra
  - wave-2
dependencies: []
ordinal: 53000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TESTING.md says just lint runs QEMU checkpatch.pl, but it does not (TASK-0043). Run it on the commits of the qemu submodule's remus branch beyond the pinned upstream tag. The missing Signed-off-by is the owner's sign-off to add, so lint must state whether it ignores that, and why.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 just lint runs checkpatch on the fork commits; a test feeds a fixture patch and asserts checkpatch's specific message
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
scripts/checkpatch.sh: fixture patch first (asserts 'ERROR: code indent should never use tabs'), then checkpatch --no-signoff on every qemu/ commit past v11.1.4; recipe just checkpatch in lint, NOT RUN in the nix sandbox; perl in the dev shell.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Commit 1e3a3da (on master, after the TASK-0046 merge). scripts/checkpatch.sh: fixture tests/checkpatch/tab-indent.patch must fail with 'ERROR: code indent should never use tabs' (checked: exit 1 with that line), then checkpatch.pl --no-signoff --terse on each qemu/ commit in v11.1.4..HEAD; errors fail, warnings print (the MAINTAINERS reminder on 'remus: drop nested submodules' and on the x-remus-cut commit). Signed-off-by: --no-signoff, stated in the recipe comment and the summary line; without it checkpatch reports 'ERROR: Missing Signed-off-by: line(s)' on every fork commit (5 now). The owner adds the sign-off; then --no-signoff can go. Nix sandbox: NOT RUN line (qemu/ is excluded from justCheck's source and has no history there), as acceptance-commit-rule does. Gate: just e2e exit 0, selftest 35 checks. Gap: the fixture proves checkpatch bites, not that the loop over fork commits does; a fork commit with a style error would fail lint by the same exit code path (pipefail).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
just lint runs QEMU checkpatch.pl (errors fail) on every fork commit past v11.1.4 after a fixture patch shows the specific tab-indent error; Signed-off-by is deliberately not judged (--no-signoff), stated in the recipe; not run in the nix sandbox.
<!-- SECTION:FINAL_SUMMARY:END -->
