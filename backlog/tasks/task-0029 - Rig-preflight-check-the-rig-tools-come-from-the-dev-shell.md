---
id: TASK-0029
title: 'Rig preflight: check the rig tools come from the dev shell'
status: To Do
assignee: []
created_date: '2026-12-13T01:52:14Z'
updated_date: '2026-12-13T08:14:45Z'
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
