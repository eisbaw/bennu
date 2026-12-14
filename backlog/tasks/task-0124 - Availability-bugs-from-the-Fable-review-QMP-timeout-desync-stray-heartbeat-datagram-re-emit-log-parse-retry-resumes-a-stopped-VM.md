---
id: TASK-0124
title: >-
  Availability bugs from the Fable review: QMP timeout desync, stray heartbeat
  datagram, re-emit log parse, retry resumes a stopped VM
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-14T16:35:01Z'
updated_date: '2026-12-14T17:10:04Z'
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
- [ ] #1 Each of (1)-(4) has a test shown red then green (a slow-QMP stand-in for (1), a junk datagram for (2), a long synthetic receiver.log or an in-memory bound check for (3), a stopped-VM cut for (4))
- [ ] #2 e2e green; no change to output-commit behaviour
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
(1) Qmp: a reply timeout poisons the connection; x-bennu-cut and the liveness query wait without a timeout. (2) junk heartbeat datagrams logged and ignored. (3) recent commits kept in memory for the replay bound. (4) a fused cut refused because the VM was not running is retried unfused without cont. Each with a red-then-green unit test.
<!-- SECTION:PLAN:END -->
