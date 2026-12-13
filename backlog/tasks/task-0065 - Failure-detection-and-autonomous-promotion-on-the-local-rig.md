---
id: TASK-0065
title: Failure detection and autonomous promotion on the local rig
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T17:56:02Z'
updated_date: '2026-12-13T19:43:09Z'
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
- [x] #1 The PoC journey passes with promotion decided by the standby's detector, not the rig; the rig log shows no promote command; kill -> promoted and kill -> next reply measured (a few runs) and set against the rig-promoted numbers
- [x] #2 The heartbeat period and timeout are settings; hyp records the expected detection bound and falsify-if before measuring
- [x] #3 Planted early detector (timeout below the heartbeat period), armed on stdin after ack K-2 with the existing arming pattern: expected verdict exactly FAIL promoted-before-kill
- [x] #4 Liveness: kill -> promoted is at most the bound registered in hyp, asserted in the journey (a slow detector would otherwise pass up to the client's 1.5 s reply timeout)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1) hyp: register period/timeout, detection and liveness bound + falsify-if before measuring. 2) Branch task-0065-detect; acceptance-only commit: journey.expected (poc-detect PASS, poc-detect-early-detector FAIL promoted-before-kill), FORMATS kill order for detection runs. 3) Code: supervisor --heartbeat ADDR --heartbeat-ms (UDP, own socket/thread); receiver --heartbeat ADDR --heartbeat-timeout-ms --vm-dir --resave, detector thread promotes via shared promote path (redo, blocks, load, resave, cont, announce) over the standby's supervisor QMP socket and stops acking; plant early-detector armed on stdin. Rig: freeze QEMU, stamp kill, cut, reap; no rig promote; observed 'promoted standby rarp <t>' after stop_captures; assert liveness bound. 4) Measure a few runs vs poc-c. 5) e2e, merge --no-ff.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Review notes (wave-3 plan): (1) 'promoted' must be derived by the rig (RARP in the capture or a query-status poll), never from the promoter's self-report. (2) The PoC flow calls sup.kill() before kill_node stamps the kill, so heartbeats stop before kill_t and detection comes out too short: stamp the kill first, or stop heartbeats through the link cut. (3) Heartbeats on the batch socket can queue behind a ~49 ms batch: use a separate socket, or count batch bytes as liveness. (4) Local rig: fence and witness latency are about 0, so these numbers do not predict the lab. (5) Known blind spot to show or state: QEMU dies while the supervisor lives, so heartbeats continue.

forward-carried from TASK-0069: (1) Write a self-promotion as an observed line, never the rig form: after stop_captures, capture::first_rarp(seen, GUEST_MAC, STANDBY, 0) -> 'promoted standby rarp <frame-t>' (or a query-status poll: 'promoted standby query-status <t>' with t stamped after the answer). A rig-form 'promoted' before the kill stays INVALID; an observed one before the kill is FAIL promoted-before-kill. (2) The AC3 plant will likely also give FAIL two-emitters: once the early standby sends its RARP the switch moves client traffic to it, and the primary's next delivered frame returns (A,B,A). Expect the reason set {promoted-before-kill, two-emitters} or keep the guest quiet until the kill; say which in journey.expected. (3) Journeys now write guest-frames (rig.write_guest_frames(&seen, &[PRIMARY, STANDBY])) instead of rig-log summaries; rig log 3, manifest 2. (4) query-status polling bounds the promotion by its period: a promotion just before the kill seen after it passes (FORMATS Known gaps).

Implemented on branch task-0065-detect (hyp 41007f2, acceptance 7d39bc1 + e6232b1, code c1b4736).
Design: supervisor UDP heartbeat every 10 ms from its own thread/socket (--heartbeat ADDR --heartbeat-ms N); receiver detector (--heartbeat ADDR --heartbeat-timeout-ms 50 --vm-dir DIR) on its own thread; on timeout it takes the apply lock (no ack after detection, so the old primary releases nothing more), logs 'detected', promotes through promote.rs (the rig's path, shared via a QMP Monitor trait, over the standby's spare supervisor.sock), logs 'self-promoted' and exits 0. A closed or broken replication stream does not end the receiver in detect mode; the detector decides. Rig: kill_node_frozen = SIGSTOP QEMU until every thread is T, stamp kill, cut links, reap; the supervisor lives until the cut. Promoted is derived from the standby's first RARP after stop_captures ('promoted standby rarp <t>'); the run asserts no rig-form promoted line and no cont/migrate-incoming/load-blocks/announce-self from the rig to the standby (commands.log).
Gotchas: (1) a plant with the client running across the kill gave INVALID ack-before-reply-frame (the early-promoted standby's reply straddled the kill); the client now holds after ack K. No two-emitters: once promoted the standby acks nothing, so the primary releases nothing. (2) kill -> cut takes 13-73 ms on a loaded host (spawned tc), and heartbeats run until the cut, so kill -> detected = cut latency + ~50 ms; registered window [40,60] falsified by that (TASK-0073). (3) The rig's QEMU reap (split-kill-ms) is not on the detection path: the standby does not wait for it. (4) After a clean commit the flake resolves the relative submodule URL ./qemu against the new GitLab origin and fails to fetch; gates ran on a tree with uncommitted backlog edits, which uses the local qemu/ checkout (owner to fix: push qemu to <origin>/qemu or adjust .gitmodules).
Blind spot shown: heartbeats come from the supervisor; kill-to-last-heartbeat-sent-ms up to 66 ms with the primary QEMU already frozen. A hung QEMU with a live supervisor is never detected (TASK-0072). Unauthenticated heartbeats: TASK-0074.

Merged 0e4590d (--no-ff); gate on the merge: nix develop -c just e2e exit 0, selftest 46 checks, 222 tests; poc-detect kill -> detected 54.7, promoted 78.0, next reply 236.9 ms; early detector FAIL promoted-before-kill. Extras filed parked: TASK-0072 (hung-QEMU blind spot), TASK-0073 (stamp-to-cut latency), TASK-0074 (unauthenticated heartbeats).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Standby-side failure detection: supervisor UDP heartbeat (10 ms, own socket) and a receiver detector (50 ms) that stops acking and promotes through the shared promotion path; the rig only kills (QEMU frozen, kill stamped, then cut) and derives promoted from the standby's RARP. poc-detect PASS with kill -> promoted <= 250 ms asserted; planted early detector FAIL promoted-before-kill. hyp H-34384181 falsified as registered on kill -> detected (rig cut latency), the bound and no-false-promotion clauses held.
<!-- SECTION:FINAL_SUMMARY:END -->
