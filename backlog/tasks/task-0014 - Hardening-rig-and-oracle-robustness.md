---
id: TASK-0014
title: 'Hardening: rig and oracle robustness'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:30Z'
updated_date: '2026-12-13T08:14:44Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies:
  - TASK-0013
ordinal: 14000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Wave-end hardening against surfaces now stable: rig, acceptance harness, full-state oracle. Scope: deep review of these tools plus findings labelled hardening at the time this task starts; anything filed later goes to wave 2. Not for spike code.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 mped-architect and qa-test-runner reviews run; gate-breaking findings fixed, rest filed
- [ ] #2 Fixtures added for every failure class found since TASK-0006/0007 that has none
- [ ] #3 nix flake check passes (lint and unit tests only) and just e2e stays within its time budget
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0005: rig review residue: TASK-0028 (rig.log v2, first-reply stamp ordering), TASK-0029 (tools from the dev shell); hyp H-d09b4b46 (orphaned guest sockets keep a netns alive, invisible to the /proc teardown check). Two-emitter rule flags a deliberate migrate-back (A,B,A).
<!-- SECTION:NOTES:END -->
