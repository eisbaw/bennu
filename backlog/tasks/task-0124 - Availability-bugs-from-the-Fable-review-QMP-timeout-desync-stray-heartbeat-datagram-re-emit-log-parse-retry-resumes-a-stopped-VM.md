---
id: TASK-0124
title: >-
  Availability bugs from the Fable review: QMP timeout desync, stray heartbeat
  datagram, re-emit log parse, retry resumes a stopped VM
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T16:35:01Z'
updated_date: '2026-12-14T17:37:32Z'
labels:
  - wave-5
  - fable-review
  - bug
dependencies: []
ordinal: 122000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 read-only review of master 82195be, 2026-12-14; mechanisms read from code, gains are estimates. (1) qmp::REPLY_TIMEOUT is 10 s but the 8 GiB seed cut takes 7.4-10.4 s: cut_fork treats a timeout as 'retry once' and sends a second x-bennu-cut on the same socket, so replies desynchronise and the supervisor exits on a cut that succeeded; start_liveness ends its thread on a query-status timeout leaving pending set forever, so detect::Stall::step can report qemu-stall-us >= QEMU_STALL and the standby promotes falsely. Fix: never reuse a QMP connection after a reply timeout; cut timeout scaled to RAM or none; the liveness thread keeps waiting. (2) receiver::run_detector and drain_heartbeats propagate detect::parse errors with ?, start_detector exits the process: one stray UDP datagram on the heartbeat port kills the standby (separate from TASK-0074 auth). Fix: log and ignore. (3) receiver::prepare_reemit reads all of receiver.log (fs::read_to_string) and journal::replay_bound parses every line at failover; cost grows with uptime and after_promotion joins it before re-emit. Fix: keep the last (epoch, acked_t) pairs in memory, drop the log parse. (4) If the fused cut fails because the VM was not running (operator stop, guest panic, I/O-error pause), the unfused retry in cut_fork succeeds and then sends cont, resuming a VM someone else stopped. Minor, filed for the record: GSO frames are dropped in filter_bennu_append_frame with only a warn_report; with --inflight K>1 the re-emit covers only the newest committed epoch (K>1 is parked).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Each of (1)-(4) has a test shown red then green (a slow-QMP stand-in for (1), a junk datagram for (2), a long synthetic receiver.log or an in-memory bound check for (3), a stopped-VM cut for (4))
- [x] #2 e2e green; no change to output-commit behaviour
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
(1) Qmp: a reply timeout poisons the connection; x-bennu-cut and the liveness query wait without a timeout. (2) junk heartbeat datagrams logged and ignored. (3) recent commits kept in memory for the replay bound. (4) a fused cut refused because the VM was not running is retried unfused without cont. Each with a red-then-green unit test.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Red then green (unit tests, fake QEMU over a socket pair where QMP is involved): qmp::a_late_reply_is_never_the_next_commands, supervisor::a_slow_liveness_answer_keeps_the_questions_going, receiver::a_stray_datagram_does_not_end_the_heartbeat_watch, journal::the_commit_record_stays_bounded, supervisor::a_retried_cut_resumes_only_a_vm_it_stopped. All five failed on the old behaviour (refactored first, then fixed). Limits: (4) is judged on the fork's error text 'the VM must be running (resume)'; the unfused cut path (cross-check runs, test only) still sends stop/cont itself and would resume an operator-stopped VM; no rig scenario stops the VM mid-run. A hung QEMU now blocks the supervisor in x-bennu-cut without bound: detection of that is the heartbeat's stall-us (TASK-0072), as before for every other stall. Gate: just e2e exit 0 (602 s) on the merge.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
QMP timeouts put a connection out of step instead of desynchronising it; the cut and liveness query wait unbounded; stray heartbeat datagrams are ignored; the replay bound comes from an in-memory record of the last k+1 commits; a retried cut leaves a VM stopped by someone else stopped.
<!-- SECTION:FINAL_SUMMARY:END -->
