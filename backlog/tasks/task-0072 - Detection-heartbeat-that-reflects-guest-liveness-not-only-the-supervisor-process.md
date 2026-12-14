---
id: TASK-0072
title: >-
  Detection: heartbeat that reflects guest liveness, not only the supervisor
  process
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T19:23:37Z'
updated_date: '2026-12-14T13:39:18Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
ordinal: 72000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The detector's heartbeat comes from a supervisor thread (forward-carried from TASK-0065). A QEMU that hangs or dies while the supervisor lives keeps heartbeats going: on the rig, heartbeats were sent up to 66 ms after the primary's QEMU was frozen (kill-to-last-heartbeat-sent-ms in poc-detect runs). The supervisor does exit on QMP EOF, so a dead QEMU is caught; a hung one (SIGSTOP, deadlock) is not. Options: tie each heartbeat to a QMP round trip or to cut progress; a journey that freezes QEMU without cutting links and expects promotion.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 A journey with the primary QEMU frozen and links up shows the outcome (promotion or a named blind spot) in journey.expected
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Heartbeat carries QEMU's liveness age: a supervisor thread does query-status on a 4th monitor (liveness.sock) every period; each heartbeat carries qemu-age-us (sender clock). Standby: a heartbeat with age over a bound = QEMU stalled -> detect (no probe). Probe refusal cap -> time bound on silence (hung supervisor and starved sender are indistinguishable from the standby). Rig: freeze fault (SIGSTOP of QEMU or supervisor on ack K, links up), rig log 'freeze' trigger in the checker; journeys fence-freeze-qemu / fence-freeze-supervisor. Measure bounds and stress at load ~100.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0113: the detector's ICMP confirm step refuses up to 3 claims in a row while the primary's kernel answers (detect::PROBE_MAX_REFUSALS), so a hung supervisor/QEMU on a live kernel is detected ~200 ms after its last heartbeat instead of 50 ms. A progress check here could replace that cap.

Built: 4th QMP monitor liveness.sock; supervisor thread asks query-status every heartbeat period; heartbeat carries qemu-stall-us = outstanding time counted only over samples with no progress in schedstat (QEMU main thread on/waiting for a CPU, vCPU or liveness thread waiting for one; detect::Stall). Standby: stall >= QEMU_STALL (200 ms) while a generation is held -> detected, cause qemu-stalled, no probe (not during the seed: its cut holds QEMU up to ~540 ms at load ~100). Cap removed: PROBE_MAX_REFUSALS -> SILENT_BOUND 200 ms since last heartbeat (cause silent-bound); rationale: hung supervisor and starved sender are indistinguishable from the standby, so only time separates them; 200 ms > 130 ms largest sender stall (TASK-0114) and equals the old cap's effective bound.
Rejected: unanswered time alone. 150 ms: 1 false qemu-stalled in 30 stress runs (157 ms, load 114-121; hyp H-5287c305 falsified). 300 ms: 1 in 30 again (311 ms, load 74-93, whole primary CPU-starved; H-72784326 falsified). Final: 0 in 30 (load p50 105, 86-141), largest stall while held 0 in every run (H-c39dd66f supported 0.7, n modest).
Journeys: fence-freeze-qemu (in e2e), fence-freeze-supervisor (just freeze); rig log 'freeze <node>-<process> after-ack K' accepted by the checker as a fence run's fault. Bounds stated: QEMU frozen 230 ms (QEMU_STALL + 3 periods), measured 202-225 at load 93-114; supervisor frozen 260 ms (SILENT_BOUND + timeout + probe deadline), measured 200-219. Promotion after detection still grows with load (fence cut 1.06 s and device load 1.09 s in one run at load ~120).
Gotchas: the seed guard (held > 0) is load-bearing; heartbeat-gaps' first window includes the seed; perl s||| with escaped | in the pattern becomes alternation (mangled files twice); cargo fmt reformats unrelated files (reverted).
Limits: discriminator needs /proc of QEMU's threads (supervisor on QEMU's host and PID namespace); a hung main loop whose vCPU keeps waiting for a CPU counts as starved while that lasts; a stuck guest (vCPU) is replicated, not failed over.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Heartbeats carry qemu-stall-us (liveness query on a 4th QMP monitor, stall counted only over schedstat samples without progress); standby detects a hung QEMU at 200 ms without the probe; the probe's 3-refusal cap became SILENT_BOUND 200 ms. fence-freeze-qemu (e2e) and fence-freeze-supervisor (just freeze) PASS: detected 202-225 ms (bound 230) and 200-219 ms (bound 260) at load 93-114. Stress at load ~105: 0 false detections in 30 runs (unanswered-time bounds of 150 and 300 ms each had 1 in 30). Merged 64b7164; gate just e2e exit 0 (570 s wall, rig steps 396 s).
<!-- SECTION:FINAL_SUMMARY:END -->
