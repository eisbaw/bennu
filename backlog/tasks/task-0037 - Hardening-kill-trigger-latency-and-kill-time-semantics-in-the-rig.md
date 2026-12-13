---
id: TASK-0037
title: 'Hardening: kill trigger latency and kill-time semantics in the rig'
status: To Do
assignee: []
created_date: '2026-12-13T05:31:32Z'
updated_date: '2026-12-13T08:11:40Z'
labels:
  - hardening
  - wave-1
dependencies: []
ordinal: 37000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by QA on TASK-0008. Rig::kill_node cuts the node's links one after another, each a spawned tc command (about 10 ms idle each), and logs 'kill' only after all cuts; the scenario's trigger loop polls the client log every 2 ms. K-th ack to kill was 30-89 ms idle and up to 0.57 s under heavy load (144 busy loops on 48 cores), which made short-tailed runs INVALID client-idle-after-kill. TASK-0008 widened the schedule's post-kill margin to 100..130 transactions (about 1 s), a time budget rather than a structural fix. Also open: the no-op SIGKILL case (links cut, QEMU alive) is detected only because the guest retransmits its last reply after the cut drops the client's ACK (hyp H-bc6a543f, gap G-17297099): a timing race, not designed detection.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 All of a node's cuts are applied in one step (e.g. tc -batch) and the K-th-ack-to-kill latency is measured and recorded in the rig log or artifacts
- [ ] #2 FORMATS.md or the rig docs state what the kill stamp means (first cut, last cut, or SIGKILL) and the rig follows it
- [ ] #3 A no-op SIGKILL with real cuts is caught by design (e.g. the rig verifies the QEMU pid is gone independently of its own reap), with a planted test
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0018: AC1 is done in part. Rig::cut_all applies all of a node's cuts in one 'tc -batch' (kill_node and cut use it), and every journey logs 'note kill latency: ack K at t, kill at t: N us' in rig.log. Measured ack K to kill: unprotected tens of ms when idle; migration 162-407 ms idle and up to 2632 ms with load average ~146 (that includes the migration itself). AC2 (what the kill stamp means) and AC3 (no-op SIGKILL caught by design) are untouched.
<!-- SECTION:NOTES:END -->
