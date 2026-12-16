---
id: TASK-0185
title: 'Write-heavy guests: output held about 1 s per 512 MiB rewritten between cuts'
status: To Do
assignee: []
created_date: '2026-12-16T13:50:13Z'
labels:
  - wave-4
  - mvp
dependencies: []
priority: low
ordinal: 181000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0184. A guest that rewrites more memory between cuts than the link ships in a few ms holds its replies for the whole seal+ship+ack: ~1 s per 512 MiB, 4-7 s at 2 GiB on the rig; once the guest's ARP reply was held long enough that a client could not connect. Decision 2026-12-16 (orchestrator via mark-emulator, KISS): MVP documents it as a limit and builds nothing. Options when a real workload needs it: cap the dirty rate (auto-converge style vCPU throttle) when a batch exceeds a bound, or pre-ship pages before the cut (PoC-F, TASK-0106/0107). Measure a real workload's dirty rate on the lab first.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A real target workload's dirty rate is measured; the limit is fixed or the decision to keep it is recorded in the PRD
<!-- AC:END -->
