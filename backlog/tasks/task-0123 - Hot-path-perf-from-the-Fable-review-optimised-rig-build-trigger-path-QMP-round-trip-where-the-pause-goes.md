---
id: TASK-0123
title: >-
  Hot-path perf from the Fable review: optimised rig build, trigger-path QMP
  round trip, where the pause goes
status: To Do
assignee: []
created_date: '2026-12-14T16:34:59Z'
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
- [ ] #1 opt-level 3 for bennu-rig in the dev profile (or devdelta moved beside the codec); fused-kv and pocj-kv hold, pause and sup CPU/cut before/after, ~3 runs, in eval/comparison.md
- [ ] #2 The trigger loop no longer queries before reading a queued OUTPUT_HELD; output-commit journeys still PASS
- [ ] #3 Pause split from existing stamps (stop->stopped, cont->resumed, in-QEMU parts) at 1 and 4 vCPUs recorded; one pinning/priority run if the handoffs dominate
<!-- AC:END -->
