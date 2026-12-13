---
id: TASK-0033
title: 'Hardening: acceptance-commit rule misses unstaged edits before commit -a'
status: Done
assignee: []
created_date: '2026-12-13T04:00:47Z'
updated_date: '2026-12-13T17:53:50Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 33000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred from the TASK-0006 deep gate. 'just lint' checks HEAD and the index; edits to acceptance/ and other paths left unstaged and then committed with 'git commit -a' are only caught by the HEAD check at the next lint. Related: TASK-0027 (pre-commit hook / range check).
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0027. Same rule, same fix (a pre-commit hook runs on what git actually commits, covering commit -a).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0027: Same rule, same fix (a pre-commit hook runs on what git actually commits, covering commit -a).
<!-- SECTION:FINAL_SUMMARY:END -->
