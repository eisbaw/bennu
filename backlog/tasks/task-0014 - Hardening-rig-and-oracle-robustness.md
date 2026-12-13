---
id: TASK-0014
title: 'Hardening: rig and oracle robustness'
status: Done
assignee: []
created_date: '2026-12-12T22:35:30Z'
updated_date: '2026-12-13T17:53:48Z'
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

forward-carried from TASK-0007 (scoped down): still to do here: AC3 round trip (capture A, restore into a second paused QEMU, capture B, equal modulo the ignore-list), AC5 blind spots listed in acceptance/, and the ignore-list itself (kvmclock/TSC/timer fields, each with a reason, plus a fixture that a field off the list still fails). Known blind spots now: non-shared RAM blocks in the device stream (ROM/BIOS ~200 KB) are listed by analyze-migration -d state with sizes only; a device-only load writes the kvmclock page (0x198a000 on the reference guest), so compare a standby RAM before it loads. Tool: crates/remus-rig/src/oracle.rs, remus-rig ram-diff / dev-diff.

TASK-0051 triage (owner steer: rapid R&D, no hardening): obsolete. Its oracle scope is done: round trip after load, ignore-list (acceptance/devstate.ignore) and blind spots (acceptance/BLINDSPOTS.md) landed with TASK-0047 (5063479, b408285); ROM blocks are shipped and compared since TASK-0045 (b1a62bd). Its rig residue was filed separately (TASK-0028 done; TASK-0029 merged into TASK-0034), H-d09b4b46 stays in hyp. The remaining AC (a deep review of rig/harness/oracle) is the hardening the owner has stopped.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as obsolete: Its oracle scope is done: round trip after load, ignore-list (acceptance/devstate.ignore) and blind spots (acceptance/BLINDSPOTS.md) landed with TASK-0047 (5063479, b408285); ROM blocks are shipped and compared since TASK-0045 (b1a62bd). Its rig residue was filed separately (TASK-0028 done; TASK-0029 merged into TASK-0034), H-d09b4b46 stays in hyp. The remaining AC (a deep review of rig/harness/oracle) is the hardening the owner has stopped.
<!-- SECTION:FINAL_SUMMARY:END -->
