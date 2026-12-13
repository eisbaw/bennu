---
id: TASK-0065
title: Failure detection and autonomous promotion on the local rig
status: To Do
assignee: []
created_date: '2026-12-13T17:56:02Z'
updated_date: '2026-12-13T18:01:17Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Review notes (wave-3 plan): (1) 'promoted' must be derived by the rig (RARP in the capture or a query-status poll), never from the promoter's self-report. (2) The PoC flow calls sup.kill() before kill_node stamps the kill, so heartbeats stop before kill_t and detection comes out too short: stamp the kill first, or stop heartbeats through the link cut. (3) Heartbeats on the batch socket can queue behind a ~49 ms batch: use a separate socket, or count batch bytes as liveness. (4) Local rig: fence and witness latency are about 0, so these numbers do not predict the lab. (5) Known blind spot to show or state: QEMU dies while the supervisor lives, so heartbeats continue.
<!-- SECTION:NOTES:END -->
