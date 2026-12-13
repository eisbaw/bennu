---
id: TASK-0065
title: Failure detection and autonomous promotion on the local rig
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-13T17:56:02Z'
updated_date: '2026-12-13T18:49:19Z'
labels:
  - poc
  - wave-3
dependencies:
  - TASK-0069
ordinal: 65000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD milestone 4 groundwork. Until now the rig promotes the standby straight after the kill. Project code must decide promotion instead: a heartbeat on the replication link (the receiver sees batches and heartbeats from the supervisor), a timeout, then promotion through the existing path (redo, device load, blocks, cont, announce-self). The rig only kills. Measure kill -> detection -> promoted -> next reply. A heartbeat timeout below the client's 200 ms RTO floor is the target to evaluate, not assume. TASK-0035 AC1 becomes live: promoted-before-kill must be FAIL.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The PoC journey passes with promotion decided by the standby's detector, not the rig; the rig log shows no promote command; kill -> promoted and kill -> next reply measured (a few runs) and set against the rig-promoted numbers
- [ ] #2 The heartbeat period and timeout are settings; hyp records the expected detection bound and falsify-if before measuring
- [ ] #3 Planted early detector (timeout below the heartbeat period), armed on stdin after ack K-2 with the existing arming pattern: expected verdict exactly FAIL promoted-before-kill
- [ ] #4 Liveness: kill -> promoted is at most the bound registered in hyp, asserted in the journey (a slow detector would otherwise pass up to the client's 1.5 s reply timeout)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1) hyp: register period/timeout, detection and liveness bound + falsify-if before measuring. 2) Branch task-0065-detect; acceptance-only commit: journey.expected (poc-detect PASS, poc-detect-early-detector FAIL promoted-before-kill), FORMATS kill order for detection runs. 3) Code: supervisor --heartbeat ADDR --heartbeat-ms (UDP, own socket/thread); receiver --heartbeat ADDR --heartbeat-timeout-ms --vm-dir --resave, detector thread promotes via shared promote path (redo, blocks, load, resave, cont, announce) over the standby's supervisor QMP socket and stops acking; plant early-detector armed on stdin. Rig: freeze QEMU, stamp kill, cut, reap; no rig promote; observed 'promoted standby rarp <t>' after stop_captures; assert liveness bound. 4) Measure a few runs vs poc-c. 5) e2e, merge --no-ff.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Review notes (wave-3 plan): (1) 'promoted' must be derived by the rig (RARP in the capture or a query-status poll), never from the promoter's self-report. (2) The PoC flow calls sup.kill() before kill_node stamps the kill, so heartbeats stop before kill_t and detection comes out too short: stamp the kill first, or stop heartbeats through the link cut. (3) Heartbeats on the batch socket can queue behind a ~49 ms batch: use a separate socket, or count batch bytes as liveness. (4) Local rig: fence and witness latency are about 0, so these numbers do not predict the lab. (5) Known blind spot to show or state: QEMU dies while the supervisor lives, so heartbeats continue.

forward-carried from TASK-0069: (1) Write a self-promotion as an observed line, never the rig form: after stop_captures, capture::first_rarp(seen, GUEST_MAC, STANDBY, 0) -> 'promoted standby rarp <frame-t>' (or a query-status poll: 'promoted standby query-status <t>' with t stamped after the answer). A rig-form 'promoted' before the kill stays INVALID; an observed one before the kill is FAIL promoted-before-kill. (2) The AC3 plant will likely also give FAIL two-emitters: once the early standby sends its RARP the switch moves client traffic to it, and the primary's next delivered frame returns (A,B,A). Expect the reason set {promoted-before-kill, two-emitters} or keep the guest quiet until the kill; say which in journey.expected. (3) Journeys now write guest-frames (rig.write_guest_frames(&seen, &[PRIMARY, STANDBY])) instead of rig-log summaries; rig log 3, manifest 2. (4) query-status polling bounds the promotion by its period: a promotion just before the kill seen after it passes (FORMATS Known gaps).
<!-- SECTION:NOTES:END -->
