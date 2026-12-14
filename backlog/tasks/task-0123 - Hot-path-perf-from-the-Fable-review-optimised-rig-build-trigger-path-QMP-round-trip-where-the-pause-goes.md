---
id: TASK-0123
title: >-
  Hot-path perf from the Fable review: optimised rig build, trigger-path QMP
  round trip, where the pause goes
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T16:34:59Z'
updated_date: '2026-12-14T17:26:24Z'
labels:
  - wave-5
  - fable-review
  - perf
dependencies: []
ordinal: 121000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 read-only review of master 82195be, 2026-12-14; mechanisms read from code, gains are estimates. (1) Cargo.toml sets opt-level 3 only for bennu-wire, bennu-pagecodec, lz4_flex; eval and e2e run target/debug/bennu-rig, so devdelta::encode (byte loop over ~79 KB device state, in every hold between resume and ship in supervisor::cut_fork) runs unoptimised; est. 1-2.5 ms off hold p50 and most of the 2.3-3.3 ms sup CPU/cut. (2) supervisor::wait_for_output_event starts next_watch = now, so every entry does an x-bennu-queue QMP round trip before reading an already-queued OUTPUT_HELD; start at now + WATCH (est. 0.1-0.3 ms per back-to-back cut); a due pre-ship round also runs before the queued event (opt-in path). (3) 2-3 ms of the 5.2-6.7 ms pause is outside save+sync+copy: QMP dispatch, vm_stop/vm_start and per-vCPU run_on_cpu handoffs; supervisor.log already has stopped_t-stop_t and resumed_t-cont_t, read those first.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 opt-level 3 for bennu-rig in the dev profile (or devdelta moved beside the codec); fused-kv and pocj-kv hold, pause and sup CPU/cut before/after, ~3 runs, in eval/comparison.md
- [x] #2 The trigger loop no longer queries before reading a queued OUTPUT_HELD; output-commit journeys still PASS
- [x] #3 Pause split from existing stamps (stop->stopped, cont->resumed, in-QEMU parts) at 1 and 4 vCPUs recorded; one pinning/priority run if the handoffs dominate
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
opt-level 3 for bennu-rig in dev; wait_for_output_event starts its watch at now+WATCH; pause split from supervisor stamps; fused-kv/pocj-kv before/after via eval-table
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Measured (eval/comparison.md 'Hot path'): sup CPU/cut fused 3.0-3.3 -> 1.9-2.0 ms, pocj 2.5-3.2 -> 1.9-2.2; fused hold 15.1-16.0 -> 12.8-14.6; pause unchanged (QEMU's). x-bennu-queue queries per fused run 153 -> 0. Pause split: stop->stopped 2.3-4.0 ms is the largest part (QMP dispatch + vm_stop), save 2.3-3.1, scan+copy 1.0-1.3, sync 0.14, other 0.01, cont->reply 0.4-1.0; same at 4 vCPUs. One pinned run (BENNU_PIN_PRIMARY=24-35) was worse. Not done: a QEMU stamp at command entry to split dispatch from vm_stop; a due PoC-F pre-ship round still runs before a queued OUTPUT_HELD (opt-in path, parked). Build: bennu-rig incremental 6.8 -> 9.5 s, full 78 s. Gate: just e2e exit 0, 548 s.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
bennu-rig built at opt-level 3 in dev; the output trigger reads a queued OUTPUT_HELD before any queue query; poc-report prints the in-QEMU remainder; before/after and the pause split in eval/comparison.md, with a baseline-shift note at the top.
<!-- SECTION:FINAL_SUMMARY:END -->
