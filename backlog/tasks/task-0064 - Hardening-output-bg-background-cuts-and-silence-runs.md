---
id: TASK-0064
title: 'Hardening: output-bg background cuts and silence runs'
status: To Do
assignee: []
created_date: '2026-12-13T17:45:14Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
ordinal: 64000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Parked from TASK-0049 (output-bg became the default cut policy by hyp H-307f6072). Known gaps, none gate-breaking:
- The background interval is fixed (1 s, --background-ms) and the only value measured. An idle guest ships ~0.25 MB/s of device state forever; no backoff, no dirty-count awareness (QEMU could report the dirty count without a cut). Measure 250 ms and 4 s; consider skipping a background cut whose last batch was device state only.
- The first reply can wait behind one in-flight background batch (fixed 4 MiB set, T=4 s: 134 vs 62 ms p50). No pipelining (PRD non-goal), so no fix short of a smaller or aborted background batch.
- min_gap does not apply to background cuts; background on the netlink/tc gates goes through policy::decide but was never run.
- An empty background epoch still pays an x-remus-release QMP round trip (1-2.5 ms, guest running); the gate needs it to keep one epoch in flight.
- Silence runs: the 'schedule' artifact keeps the journey's drawn transaction count, 'measure' has the real one (25); the first frame after the silence is taken as the reply without checking it is the TCP reply.
- poc-d-output-bg-quiet kills after two acknowledged background batches; a kill during a background batch's transfer is not swept, and the crash sweep runs under output (pinned), not output-bg.
- 3 runs per point on a loaded host (load 13-31).
<!-- SECTION:DESCRIPTION:END -->
