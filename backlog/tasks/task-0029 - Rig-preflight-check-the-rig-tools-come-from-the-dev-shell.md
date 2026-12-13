---
id: TASK-0029
title: 'Rig preflight: check the rig tools come from the dev shell'
status: Done
assignee: []
created_date: '2026-12-13T01:52:14Z'
updated_date: '2026-12-13T17:53:53Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies:
  - TASK-0005
ordinal: 29000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
holder::preflight only checks that each tool in TOOLS is on PATH. On a host with its own tcpdump/arping (a different arping flavour) the host binary would be used and fail later with a less clear message. Check they resolve under /nix/store (or compare with the dev shell's PATH) and say 'run inside nix develop'.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 preflight fails naming the tool when a host binary shadows the dev shell's
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0034. Both are rig/guest startup robustness polish; one task.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0034: Both are rig/guest startup robustness polish; one task.
<!-- SECTION:FINAL_SUMMARY:END -->
