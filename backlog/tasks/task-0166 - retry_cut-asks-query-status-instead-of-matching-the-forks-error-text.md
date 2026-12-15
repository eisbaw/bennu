---
id: TASK-0166
title: retry_cut asks query-status instead of matching the fork's error text
status: To Do
assignee: []
created_date: '2026-12-15T19:46:29Z'
labels:
  - safety
dependencies: []
priority: medium
ordinal: 163000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. supervisor::retry_cut matches the fork's text 'the VM must be running (resume)'; a reworded message resumes a VM an operator or an I/O error stopped. Ask query-status on the failure path.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Unit test with a fake QEMU: a stopped VM is not resumed whatever the error text
<!-- AC:END -->
