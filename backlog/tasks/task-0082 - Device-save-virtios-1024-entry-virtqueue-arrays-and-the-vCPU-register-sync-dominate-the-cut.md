---
id: TASK-0082
title: >-
  Device save: virtio's 1024-entry virtqueue arrays and the vCPU register sync
  dominate the cut
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T21:17:29Z'
updated_date: '2026-12-14T19:24:51Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 82000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0080's profile (vmstate_downtime_save and vm_state_notify tracepoints, txn workload): with vmdesc off and ICH9 chip_config as one buffer, the device save is still 2.5-5.7 ms (load dependent), virtio-net alone 1.2-2.5 ms: vmstate_virtio saves several VIRTIO_QUEUE_MAX (1024) VirtQueue struct arrays (ring state, ring size, packed) one field put at a time. cpu_synchronize_all_states() before the first section costs about 1.3 ms. Options: save only the used queues (a stream-format change, so the standby must be the fork too), or a cheaper put path for struct arrays. Needed for txn pause p50 <= 5 ms.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Per-device save profile before and after on the txn workload
- [x] #2 txn pause p50 at or below 5 ms, or the floor named with numbers
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Widened to the stop handoff (owner steer). 1) QEMU stamps in the x-bennu-cut reply: entry-t, paused-t (first stop notifier), cpusync-us, notified-t (last start notifier), started-t; rig logs them, poc-report splits the pause; one-off per-device save trace. 2) Baseline fused-kv/pocj-kv x3 at 128M/1 vCPU and 1G/4 vCPU SMP. 3) Fix the two largest pieces with small local changes (candidates: virtio queue arrays, kvmclock/TSC run_on_cpu handoffs, cpu sync). 4) Re-measure, device compare journeys + oracle, a biting plant for any stream-format change. 5) e2e, merge --no-ff, push fork first.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
COMPASS: merged with TASK-0085 as one 'pipeline speed floor' item and parked. The targets were missed by milliseconds on a loaded host, and the PRD metric is takeover time, not pause.

Findings (fused-kv, 128 MiB, 1 vCPU, one run each, load ~47-70): new x-bennu-cut stamps (entry-t, paused-t, notified-t, started-t, cpusync-us) split the old 3.6 ms stop->stopped into stop-sup 0.04 (supervisor, mark to send), dispatch 2.5 (send to handler entry), vcpus 0.12, stop notifiers 0.6. strace of the primary showed the dispatch cause: the QMP monitor reads one byte per recvmsg (can_read 1), each byte a ppoll + recvmsg + eventfd write in the monitor iothread (38821 one-byte recvmsg in one 30 s run); trace stamps put the time before the in-band enqueue (2.2 ms), enqueue->dequeue 0.13 ms. Device save per section (vmstate_downtime_save trace, traced run so inflated): virtio-net 1.86 ms, ich9_ahci 0.21, ICH9LPC 0.12, vmmouse 0.11, cpu 0.07; cpusync 0.14 (not 1.3 as TASK-0080 estimated). Fixes (fork): monitor/qmp parses a whole read without OOB (commands still run one at a time, each queued one holds a suspend); virtio and virtio-pci save per-queue state up to the last non-zero queue (count + VARRAY, validated on load; stream format change). One run after: pause p50 8.68 -> 4.07 ms, dispatch 2.52 -> 0.25, save 2.85 -> 1.04. Plant: x-bennu-cut plant-drop-vq (supervisor --plant drop-vq, scenario poc-c-drop-vq, recipe just virtio-save): checker FAIL reply-timeout query-failed and the device compare names virtio-net/virtio (the standby's load finds VQ 1 inconsistent and marks the device broken). Not in e2e: 32 s per run (client reply timeout) against the 10 min budget.

Measured (eval/comparison.md 'Pause: the monitor's byte-at-a-time read ...'), before = fork b6cd754 (stamps only), after = b17b94f, 3 seeds per cell, load 55-83: pause p50 128 MiB/1 vCPU fused-kv 6.8-15.4 -> 2.9-7.0, pocj-kv 7.6-13.5 -> 2.7-4.9 (5 of 6 runs <= 5 ms); 1 GiB/4 vCPU fused 9.1-12.9 -> 4.3-7.4, pocj 10.1-19.5 -> 4.8-7.1 (2 of 6 <= 5). txn (after only, load ~30): fused 2.6-2.9, pocj 2.4-3.0. Split after (128 MiB): dispatch 0.2-0.4, vCPUs 0.08-0.13, stop notifiers 0.5-1.1, save 0.8-1.3 (cpusync 0.09-0.19), sync 0.1, scan+copy 0.5-0.8, cont..reply 0.3-1.2. Per section after: virtio-net 1.86 -> 0.035 ms. Tried and dropped: kvmclock stop handler reading all registers (one handoff fewer): neutral at 1 vCPU, worse at 4 (6.7-13.7 ms, load 63-80). Remaining SMP floor = per-vCPU run_on_cpu handoffs: TASK-0126. Gate: nix develop -c just e2e exit 0, 488 s, 62 checks. just virtio-save exit 0 (poc-c-drop-vq FAIL reply-timeout query-failed as expected, device compare names virtio-net/virtio). Gotchas: QEMU_BIN stays the build/ path (a copied binary in build/qemu/ keeps firmware lookup); nix develop startup ~20 s with a dirty tree, nix print-dev-env cached saves it for repeated runs; the old 'reconnect with queued commands hangs' was a Python makefile keeping the socket open, not QEMU.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Pause split by new x-bennu-cut stamps; the stop handoff was QEMU's QMP monitor reading one byte per syscall (fork: whole reads without OOB), the device save was virtio's 1024-entry queue state (fork: saved up to the last used queue, a stream-format change). txn pause p50 2.4-3.0 ms; kv 128 MiB 2.7-7.0 (was 6.8-15.5); 4 vCPUs 4.3-7.5, the per-vCPU handoffs left to TASK-0126. Plant poc-c-drop-vq (just virtio-save) bites.
<!-- SECTION:FINAL_SUMMARY:END -->
