---
id: TASK-0053
title: checkpatch.pl on the fork patch in just lint
status: To Do
assignee: []
created_date: '2026-12-13T12:39:00Z'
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
- [ ] #1 just lint runs checkpatch on the fork commits; a test feeds a fixture patch and asserts checkpatch's specific message
<!-- AC:END -->
