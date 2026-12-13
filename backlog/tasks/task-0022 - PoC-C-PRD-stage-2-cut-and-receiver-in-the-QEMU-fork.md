---
id: TASK-0022
title: 'PoC-C: PRD stage-2 cut and receiver in the QEMU fork'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T23:31:11Z'
updated_date: '2026-12-13T12:26:45Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0024
  - TASK-0021
  - TASK-0017
ordinal: 22000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The PRD design proper, in the fork, kept as small as PoC-A2 and PoC-B allow. Primary: one QMP-triggered cut that parks vCPUs, saves device state to memory, then does the final dirty sync (after device save, since saving can dirty RAM; include QEMU's own bitmap for device writes, per docs/prior-art.md), copies the marked pages into one sealed batch, swaps to a clean bitmap and resumes; a sender streams the batch; no new cut while one is in flight. The dirty bitmap replaces PoC-A2's full compare; nothing else about the batch format or the supervisor has to change. Receiver: whichever of PoC-A2 (outside QEMU) or PoC-B (in-QEMU load) the PoC-B assessment picked; either way stage against the named parent, publish whole, ACK after publication, vCPUs never run before promotion. Gate: sch_plug (TASK-0023); our own epoch-tagged netfilter is a follow-up, not part of this task. The cut trigger is a QMP command so any policy (TASK-0020) can drive it. Built-in cross-check: in a debug mode every cut also runs PoC-A2's compare and fails loudly, naming the guest address, if a page differs that the bitmap did not mark (missed write). The reverse (marked but equal) is normal and counted. Depends on TASK-0017 for which dirty-tracking mode to use. Timebox: 4 days; if exceeded, record what blocked and stop.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Acceptance checker PASS over repeated seeded runs (count recorded); planted 'ACK before publication' and 'release before ACK', each with an event-triggered kill inside its window, yield FAIL naming the lost ID
- [x] #2 Planted 'clear one dirty bit before the copy' is caught by the compare cross-check and by the full-state oracle, each naming the guest address
- [x] #3 Restored standby state matches an independent capture at the same cut (full-state oracle), over repeated cuts under the transaction workload
- [x] #4 Primary pause per cut measured, shown to exclude network transfer and to scale with dirty pages, not RAM size (set against PoC-A2 and PoC-B); patch diffstat recorded
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Fork patch: QMP x-remus-cut (VM stopped): device state to a memory buffer (header+config+non-iterable devices+EOF+vmdesc, no RAM sections), then final dirty sync (KVM + QEMU bitmap), copy dirty pages of the shared RAM block, clear, write payload (A2 layout: indices, pages, blob) to a tmpfs file; reply pages/blob/timings. Supervisor capture mode 'cut' (A2 receiver/redo/promotion unchanged), optional --cross-check (A2 compare, fail on MISS). Scenarios poc-c, poc-c-early-release, poc-c-oracle, poc-c-clear-dirty-bit (+ ack-before-publication if cheap). Measure ~3 runs.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0024 (PoC-A2 measured, 3 runs, loaded host): pause p50 11.5 ms = stop 1.0 + tc block 2.6 + device-only save to postmigrate 6.3 (QEMU own 5 ms; file: URI, query-migrate/query-status polling) + cont 1.2; the 8-thread page compare (4.3 ms here, 15-25 ms if the guest touched all 128 MiB, since untouched RAM is a tmpfs hole) runs concurrently with the save, so it is not on the critical path today. Batch 0.52 MB p50 of which ~330 KB is the device stream and ~200 KB of that is ROM/BIOS RAM blocks re-sent every cut (x-ignore-shared skips only shared blocks). Ship 1.9 ms, standby stage+commit+apply+ack 5 ms, cut-to-release 19 ms, hold p50 40 ms (now mostly waiting for the next 50 ms tick), failover 238-266 ms of which 210-232 ms is the client first retransmit at the 200 ms RTO floor; promote itself (redo 2.3 + load 8 ms) is ~11 ms. Levers for PoC-C, in order: (1) save device state to memory inside QEMU and drop the migration state machine + polling (the 6 ms); (2) the dirty bitmap replaces the compare and the 128 MiB shadow is needed only for the debug cross-check (delta::sync_changed is that cross-check, ready to call); (3) skip unchanged non-shared RAM blocks (ROMs) in the device stream to halve the batch. Reusable as is: delta.rs batch format and receiver.rs run_delta/redo_latest (an outside-QEMU receiver costs ~5 ms per batch), supervisor --epochs/--reference for the full-state oracle on a resumed cut, acceptance/oracle.expected. The gate tc spawns (block 2.6 ms + release) are the next fixed cost (H-4ab51b6f).

Implementation (branch task-0022-poc-c: cc9f9f7 acceptance, eb2e65f code, merged --no-ff 3cac885; qemu remus branch 178c3e23ac).
Fork patch (diffstat: migration/remus.c +235 new, qapi/migration.json +59, migration/meson.build +1; 3 files, 294 insertions): QMP x-remus-cut {filename, skip-zero?, plant-clear-page?} on a stopped VM: device state to memory (header + configuration + non-iterable devices + EOF + vmdesc, no RAM sections; stock migrate-incoming loads it, analyze-migration parses it), then memory_global_dirty_log_sync + physical_memory_snapshot_and_clear_dirty on the one shared RAM block (KVM bitmap, manual protect, plus QEMU's own DMA writes in DIRTY_MEMORY_MIGRATION; dirty ring off), then the dirty pages and the device state written to one file in PoC-A2's payload layout. Reply: pages, blob, dirty, save-us, sync-us, copy-us. Tracking starts at the first cut (all dirty; skip-zero only on the seed) and never stops. Non-shared RAM blocks must be read-only and are not sent (lever 3 by construction: device stream 77 KB vs A2's 330 KB).
Supervisor --capture cut|cut-checked: stop, block, x-remus-cut (cross-check compare concurrently), cont, seal (delta::seal) and ship; receiver/redo/promotion unchanged. Gotchas: (1) the device stream's configuration section carries x-ignore-shared; the standby refuses a mismatch, so the primary sets it too. (2) QIOChannelBuffer's close frees its data: copy out before qemu_fclose (first version shipped 0-byte device state and only the analyze-migration step caught it). (3) migration.h poisons qemu_ram_foreach_block; use RAMBLOCK_FOREACH_MIGRATABLE under RCU. (4) checkpatch wants SPDX only; Signed-off-by left to the owner.
Results (host load avg 27-100):
- AC1: poc-c 3/3 PASS (seeds 11-13), poc-c-unchecked 3/3 PASS (seeds 1-3), plus the e2e run and dev runs. poc-c-early-release (release before ack) and poc-c-ack-before-publication (receiver acks on header, never publishes; armed while the client holds after K-1) each FAIL reply-timeout missing-id naming ID K (e.g. dadf68e27436e685:12). The gate oracle PASSes the ack plant: it cannot see a standby that lies; only the checker does.
- AC2: poc-c-clear-dirty-bit: QEMU drops the dirty bit of the highest changed page; cross-check prints missed-page 0x19b0000 and the oracle reports ram-differs 0x19b0000 (exactly 1 page). Also with the Nix-built QEMU (just qemu-nix, result-qemu).
- AC3: poc-c-oracle equal (standby RAM file vs plain copy at the last, resumed cut; device state transport-equal; a later cut differs in 31-43 named fields). Cross-check on every cut: 0 missed in 54 soak cuts.
- AC4 (partly): pause p50 12.9 ms unchecked [10.1..199.7, max = seed] / 12.4 checked = stop 1.4 + tc block 3.4 + x-remus-cut 7.0-7.3 (QEMU: device save 4.4, final dirty sync 0.11, copy 0.9; rest QMP round trip) + cont 0.6. Ship and ack are after cont (ship 2.6, standby 4.0-4.6). Batch 0.39 MB p50 (64 pages + 77 KB device state). Hold p50 39-40 ms. Failover 236-298 ms (next reply 156-224 = client RTO), load 7-30 ms. Scaling: sync is bitmap-sized (0.1 ms for 128 MiB); copy 0.9 ms at 40-111 pages vs 62-78 ms on the seed (5230 written of 32768 dirty, includes a zero scan of all RAM); no O(RAM) compare on the path. NOT shown: a controlled second dirty rate on the live guest (the guest has no knob); PoC-B not built, so no comparison with it. Verdict on lever 1: dropping the migration state machine saved ~1-2 ms only; the device save itself (4.4 ms) is the floor, and the gate tc spawns (3.4 + release) are the next fixed cost.
Hardening parked: TASK-0043.

forward-carried from TASK-0020: AC4's missing piece (a controlled second dirty rate on the live guest) now exists: guest knob remus_writer=1024:10 (measure-*-writer, raw data hyp D-c4c02596). Same x-remus-cut, netlink gate: 67 pages/batch -> copy 0.65 ms, x-remus-cut 5.0, pause 6.7 ms; 1096 pages/batch -> copy 5.0 ms (~4.5 us/page), x-remus-cut 9.5, pause 11.3 ms; device save flat at 3.05-3.16 ms; ship+ack (4.6 ms vs 49 ms) is after cont, outside the pause. The gate's tc block (2.6 ms) is gone with the netlink driver (0.08 ms). PoC-B comparison still not available.

Orchestrator: AC4 closed on TASK-0020's writer workload. That run gave a second dirty rate: copy time went from 0.65 ms (txn) to 5.0 ms (writer, about 1100 pages) while the device save stayed flat at about 3-4 ms, and network transfer is after cont. So the pause scales with dirty pages, not RAM. No PoC-B comparison: PoC-B was not built, because PoC-C took A2's outside-QEMU receiver per TASK-0021's own fallback clause. That leg of the AC is not applicable, and I am not claiming it.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-C: the x-remus-cut fork command (a 294-line patch) does the PRD stage-2 cut: device save to memory, then the final dirty sync, then copying the dirty pages into A2's batch format. A2's receiver and resident standby are reused. Pause is about 6.7-12.9 ms, dominated by the device save; 0.39 MB per cut on the txn workload; failover 236-298 ms, bounded by the client's retransmit floor. Plants (release before ACK, ACK before publication, cleared dirty bit) all bite. Limitations are in TASK-0043 (ROMs not shipped; dirty tracking can be lost on a failed cut or a stock migrate; checkpatch not in lint; no Signed-off-by).
<!-- SECTION:FINAL_SUMMARY:END -->
