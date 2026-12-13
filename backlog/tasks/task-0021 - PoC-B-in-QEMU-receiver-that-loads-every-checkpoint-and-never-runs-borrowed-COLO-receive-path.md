---
id: TASK-0021
title: >-
  PoC-B: in-QEMU receiver that loads every checkpoint and never runs (borrowed
  COLO receive path)
status: Done
assignee: []
created_date: '2026-12-12T23:31:11Z'
updated_date: '2026-12-13T12:39:28Z'
labels:
  - spike
  - wave-1
  - parked
dependencies:
  - TASK-0010
  - TASK-0019
ordinal: 21000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Question this PoC answers: does the standby need to load each checkpoint inside QEMU (so ACK means 'this generation loaded here'), or is PoC-A2's receiver outside QEMU (pages into a shared RAM file, device blob loaded once at promotion) enough? Start from TASK-0010's patch and add nothing to QEMU but what promotion needs. Standby: COLO incoming path (pages into colo_cache, device blob buffered, then reset -> flush RAM -> load devices) with both secondary-side vm_start() calls deferred until promotion (start of colo_process_incoming_thread, end of colo_incoming_process_checkpoint; migration/colo.c). Primary keeps COLO's loop for this PoC: it stays stopped through transfer and remote load, so pause = network + apply; that is measured, not fixed, here. Gate: TASK-0023. From the source: the primary's vm_start() comes only after VMSTATE_LOADED, so its QMP RESUME event means 'standby loaded this checkpoint' and is the release trigger (VMSTATE_RECEIVED is too early); COLO has no QMP checkpoint trigger and x-checkpoint-delay defaults to 20 s, but setting x-checkpoint-delay calls colo_checkpoint_notify(), which may serve as an on-demand trigger (untested); the plug block must land while the primary is stopped, so the supervisor does stop -> block -> trigger, never 'block on seeing STOP'; COLO failover does not call qemu_announce_self(), so promotion must send QMP announce-self. If the patch grows past TASK-0010's diffstat bound or the timebox, stop and record why: PoC-C then takes PoC-A2's receiver. Timebox: 2 days.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker PASS on the local rig over repeated seeded runs (count recorded); KVM exit count of the standby vCPU (query-stats or equivalent) is zero until promotion while it loaded at least N checkpoints
- [ ] #2 Planted 'release on VMSTATE_RECEIVED instead of loaded', with the kill event-triggered inside that window, yields FAIL naming the lost ID
- [ ] #3 Promote-to-first-reply and pause per cut measured and set against PoC-A and PoC-A2; patch diffstat recorded
- [ ] #4 hyp assessment: in-QEMU load per checkpoint vs load once at promotion, with the evidence for each; shortcuts listed, follow-ups filed
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0022: PoC-C reused PoC-A2's outside-QEMU receiver (stage, parent check, commit, apply, ACK) and stock migrate-incoming of the fork's device-only stream (no RAM sections, x-ignore-shared must match on both sides) at promotion; standby promote ~10 ms (redo 2.2 + load 7-8). An in-QEMU receiver is not needed for correctness or speed at this scale.

forward-carried from TASK-0020: measured on PoC-C with the output cut policy and the netlink gate: the standby side (ship+stage+apply+ack) is 4.6 ms p50 for a 0.4 MB batch but 49 ms for 4.6 MB (~95 MB/s), which bounds hold and failover freshness under a RAM-heavy guest; an in-QEMU receiver should be compared on the writer workload (remus_writer=1024:10, just poc-policies), not only on txn.

Orchestrator 2026-12-13: parked and not built. PoC-C used PoC-A2's outside-QEMU receiver (this task's fallback clause), and that receiver costs about 5 ms per batch with a promotion of about 11 ms. An in-QEMU per-checkpoint load would only matter if ACK must mean 'loaded in QEMU'; revisit in the TASK-0013 PRD review (decision 2).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Not built, not needed: PoC-C used PoC-A2's outside-QEMU receiver (PRD decision 12, and the rejected table). Closed without implementation.
<!-- SECTION:FINAL_SUMMARY:END -->
