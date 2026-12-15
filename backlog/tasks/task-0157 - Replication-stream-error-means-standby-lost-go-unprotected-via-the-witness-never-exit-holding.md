---
id: TASK-0157
title: >-
  Replication stream error means standby lost: go unprotected via the witness,
  never exit holding
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T06:45:04Z'
updated_date: '2026-12-15T19:02:12Z'
labels:
  - mvp
  - availability
dependencies: []
priority: high
ordinal: 154000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. supervisor::send_batch_bounded / send_batch return Err on connection closed or any socket error (verified: 'ship batch N: connection closed', 'ack of batch N: connection closed'), which ends the supervisor with the gate holding. A standby whose receiver crashes, restarts or reboots cleanly sends FIN, so the primary never goes sole: output held, nobody takes over. The rig cuts links before kills, so this path is untested. live_seed writes are unbounded with no sole path. Fix: treat any stream error as 'standby lost' and take the TASK-0136 sole path (hold until granted), including during live_seed.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Journey: kill the standby's receiver with links up (FIN/RST) mid-run and during a live seed: the primary goes unprotected via the witness grant, checker PASS with expect protected no, fault -> next reply recorded; planted 'exit on stream error' gives reply-timeout, red then green
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Stream error (EOF, reset, write error) in the bounded ship or ack read, or in a live seed write, ends the session as standby-lost: log it, ask the witness at once, then every --unprotected-after until granted; on the grant the TASK-0136 sole path (gate open, wait for a standby). Live seed writes bounded by --unprotected-after (no progress = lost). Plant exit-on-stream-error keeps the old exit. Journeys: fence-receiver-killed (receiver SIGKILLed, links up, on ack K; replaces fence-standby-killed in e2e), its plant, and reprotect-receiver-killed (a receiver killed mid-run, then the returning standby's receiver killed in its live seed, re-protected, then failover).
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed (merge 42a9860; gate just e2e exit 0, 520 s, load 44-60). Stream errors (EOF, reset, failed write) in send_batch_bounded and in live_seed (writes bounded by --unprotected-after as SO_SNDTIMEO) -> standby-lost, ask the witness at once then every bound, sole path. Journeys: fence-receiver-killed (e2e, replaces fence-standby-killed which moved to just standby-lost): PASS x3+gate, fault -> next reply 12.1-13.1 ms, stream error -> unprotected 0.5 ms; plant fence-receiver-killed-exit: FAIL reply-timeout outcome-mismatch x2 query-failed x3 (red), green PASS; reprotect-receiver-killed (live seed 2): the returning standby's receiver killed after its hello, supervisor logs 'standby-lost epoch 0: seed pass 1: send: Broken pipe', sole term 3, re-protected, then failover PASS x4 (kill->sole 11-14 ms mid-run, 30-42 ms in the seed). Limits: the exit plant is shown on the mid-run journey only (the seed path's red is not a separate planted run); a loss in the very first session's seed (before any client) is untested; pipelining (--inflight>1) and the PoC-A2 delta path still exit on a stream error; with unprotected-after never a stream error still exits holding. Review (mped-architect) note not acted on: a receiver that refuses a batch and closes without a reason line now looks like a lost standby (re-seed instead of a loud failure).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
A replication stream error is a lost standby: the primary goes sole via the witness at once, also during a live seed; journeys fence-receiver-killed (+exit plant) and reprotect-receiver-killed.
<!-- SECTION:FINAL_SUMMARY:END -->
