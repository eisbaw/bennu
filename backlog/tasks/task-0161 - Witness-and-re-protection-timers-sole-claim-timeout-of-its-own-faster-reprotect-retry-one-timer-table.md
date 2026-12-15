---
id: TASK-0161
title: >-
  Witness and re-protection timers: sole-claim timeout of its own, faster
  reprotect retry, one timer table
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T06:45:20Z'
updated_date: '2026-12-15T19:45:28Z'
labels:
  - availability
dependencies: []
priority: medium
ordinal: 158000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. FENCE_TIMEOUT (2 s) doubles as the sole claim's connect timeout (explains ~5 s cut -> sole in witness-return). The reprotect retry is 1 s (about 0.4 s avg lost). Timers (50 ms standby timeout that must equal witness::HOLDER_TIMEOUT, 10 ms probe, 200 ms silent bound, 1 s unprotected-after, 1 s retry, 250 ms lease poll) sit in four files coupled by value. Put them in one table; sole-claim timeout 200-500 ms; retry 100-200 ms.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 One timer table; witness-return cut -> sole and reprotect-cycles kill -> re-protected before/after
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed (merge 24d7732; gate just e2e exit 0, 509 s). crates/bennu-rig/src/timers.rs: one table (HEARTBEAT, HOLDER_TIMEOUT, PROBE_DEADLINE, SILENT_BOUND, QEMU_STALL, FENCE_TIMEOUT, SOLE_CLAIM 300 ms new, UNPROTECTED_AFTER, REPROTECT_RETRY 150 ms (was 1 s), REPROTECT_CONNECT, REPROTECT_HELLO, LEASE_POLL); old modules re-export; DETECT_TIMEOUT_MS derives from HOLDER_TIMEOUT. Sole claim and still_holder's lease read use SOLE_CLAIM instead of FENCE_TIMEOUT. Before/after seeds 1-3 interleaved, load 53-108: witness-return witness back -> sole 1480-1493 -> 858-899 ms (cut -> sole 7030-7041 -> 6406-6452: 4.05 s of it is the standby's own claim-failed after 2 x FENCE_TIMEOUT, which the journey waits for before the witness returns; remaining ~0.9 s is up to one --unprotected-after between tries); reprotect-cycles listening -> reprotected 176-1128 -> 140-400 ms; failover-cycles listening -> reprotected 659-1304 -> 301-437, promoted -> reprotected 2196-2448 -> 1598-2295, 9/9 PASS both. Node start (0.6-1.4 s at this load) now dominates re-protection. Not done: the standby's claim timeout (2 x FENCE_TIMEOUT = 4 s against an unreachable witness) left as is; the claim must wait for a fence.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
One timer table (timers.rs); sole claim 300 ms; reprotect retry 150 ms; witness back -> sole ~0.6 s faster, listening -> reprotected ~0.4-0.8 s faster.
<!-- SECTION:FINAL_SUMMARY:END -->
