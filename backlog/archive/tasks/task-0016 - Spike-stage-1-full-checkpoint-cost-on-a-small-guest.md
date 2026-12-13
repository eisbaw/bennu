---
id: TASK-0016
title: 'Spike: stage-1 full checkpoint cost on a small guest'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:45Z'
updated_date: '2026-12-13T08:14:49Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0002
  - TASK-0003
  - TASK-0004
  - TASK-0007
ordinal: 16000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Is PRD stage 1 (full checkpoint each cut) viable as the first protocol? Using existing QEMU mechanisms, repeatedly capture a running small guest and restore in a second QEMU. Before measuring, derive and commit in hyp numeric thresholds (max pause, min cut rate) from the reply-latency budget. Pause is measured from outside the guest (gap in a host-timestamped stream the guest emits, or the client's reply gap), never from a guest clock: QEMU saves kvmclock at stop and writes it back at cont (hw/i386/kvm/clock.c), so a guest reading kvmclock sees almost no stall. Measure both the full stream and the device-only stream (RAM on a shared memory-backend-file with x-ignore-shared), since PoC-A2 (TASK-0024) builds on the latter. Note that save-to-file overhead inflates numbers versus a real protocol. Runs beside PoC-A (TASK-0019), which no longer waits for it. Timebox: 2 days.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Thresholds committed in hyp before the first measurement
- [ ] #2 Guest-observed pause and checkpoint size over many repetitions for two RAM sizes; raw data committed
- [ ] #3 Restored state checked with the full-state oracle, not only by booting
- [ ] #4 hyp assessment against the thresholds with linked evidence
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0003: QEMU is pinned: v11.1.4 on local branch remus, machine pc-q35-11.1, -cpu IvyBridge-v2 (use ',enforce'), -accel kvm. Use $QEMU_BIN (default build/qemu/qemu-system-x86_64 from 'just qemu-build'; parity: 'just qemu-nix' then QEMU_BIN=result-qemu/bin/qemu-system-x86_64). 'nix build .#qemu' builds the qemu commit recorded in HEAD unless something outside qemu/ is dirty (PRD pitfall), so test uncommitted QEMU edits with qemu-build only. Build has KVM+TCG, slirp, replication, colo-proxy; no audio/GUI/docs/vhost/tools (qemu-img absent). Record 'just qemu-describe' in run artifacts.

Dropped per COMPASS consult (2026-12-13): TASK-0019 AC3 measures pause and size per full checkpoint.
<!-- SECTION:NOTES:END -->
