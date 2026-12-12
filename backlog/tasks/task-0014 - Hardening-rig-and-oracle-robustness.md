---
id: TASK-0014
title: 'Hardening: rig and oracle robustness'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:30Z'
labels:
  - hardening
  - wave-1
dependencies:
  - TASK-0013
ordinal: 14000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Wave-end hardening against surfaces that are now stable: rig, acceptance harness, full-state oracle. Deep review of these tools, more planted-fault fixtures, flake check, and every deferred finding filed during wave 1. Not for spike code.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 mped-architect and qa-test-runner reviews run; gate-breaking findings fixed, rest filed
- [ ] #2 Each oracle has at least one planted fault per failure class it claims to detect
- [ ] #3 nix flake check passes and runs the commit gate
<!-- AC:END -->
