---
id: TASK-0042
title: 'Hardening: PoC-A2 delta path'
status: To Do
assignee: []
created_date: '2026-12-13T10:14:48Z'
updated_date: '2026-12-14T22:20:47Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
priority: low
ordinal: 42000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Consolidated hardening ideas from TASK-0024 (PoC-A2), deliberately out of PoC scope:
- Batch integrity is CRC32 against corruption only; no authentication. Fine on the rig's private segment.
- Receiver allocates the payload from the header's lengths before checking them against the RAM size: bound pages by RAM pages and the blob by a limit.
- One receiver connection, no retry/reconnect; on reconnect the standby should report its held generation (PRD 'transfer interrupted', invariant 6). Same gap as TASK-0041 for PoC-A.
- Crash points on the standby (after commit before apply, mid-apply, after apply before ack) are covered by a unit test of redo_latest, not by a rig sweep with a killed receiver.
- Supervisor reads the shared RAM through an mmap while QEMU may write it; it reads only while the guest is stopped (documented in mapping.rs), nothing enforces that.
- COMPARE_THREADS fixed at 8 (measured on the dev host); make it a parameter or derive it.
- The full RAM-size shadow on the primary doubles RAM use; keep or drop it once PoC-C's dirty tracking exists (cross-check mode needs it).
- The oracle's analyze-migration.py path is compile-time (the qemu/ submodule) and needs python3 on PATH (dev shell): fine for the rig, not for a packaged tool.
- Device stream carries ~200 KB of ROM/BIOS RAM blocks every cut (x-ignore-shared skips only shared blocks); skipping unchanged ones would halve the batch.
- mapping.rs hard-codes the x86-64 mmap constants without a cfg gate; Mapped::as_slice is a safe fn over memory another process writes (make it unsafe or tie it to proof the guest is stopped).
- poc.rs stop_receiver discards the receiver's exit status; a receiver that died early shows only as the supervisor's failed ack read.
- The drop-page plant fails the run ('plant void') if the last batch has no changed page; never seen (timer pages change every epoch).
- A rig-level kill between batch commit and ack on the standby (half applied, then redo) is not exercised; kill-mid-ship kills during receive, before commit.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0041 (closed obsolete): capture capacity: the replication segment needed MTU 9000 and a 32 MiB ring so tcpdump keeps up with ~1 GB of checkpoint stream per run on a loaded host; a bigger guest or faster cuts will hit it again. Consider filtering the repl payload out of the capture, stating what is lost.

TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority medium for the lab: the receiver and delta format are still the fork-cut path (receiver.rs, delta.rs). Over a real network: one connection and no reconnect/held-generation report (PRD 'transfer interrupted', invariant 6), payload allocated from header lengths before bounds checks (receiver.rs vec![0; payload_len]), CRC32 without authentication. Bullets about PoC-A2's shadow compare (COMPARE_THREADS, full shadow) die with PoC-A2.
<!-- SECTION:NOTES:END -->
