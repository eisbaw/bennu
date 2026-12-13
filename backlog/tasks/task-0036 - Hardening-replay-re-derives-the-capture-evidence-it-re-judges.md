---
id: TASK-0036
title: 'Hardening: replay re-derives the capture evidence it re-judges'
status: To Do
assignee: []
created_date: '2026-12-13T05:31:28Z'
updated_date: '2026-12-13T08:14:48Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 36000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by QA on TASK-0008. 'remus-harness replay --run DIR' (just replay) re-judges client.log, manifest, rig.log and query only. The capture-derived rig.log lines (first-reply-after-kill, emitted-after-kill, written by Rig::log_capture_evidence) are trusted as written: replacing capture/primary-up.pcap with garbage, or moving capture/, schedule, params, qemu and guest out, still 'reproduces'. So a bug in the capture analysis cannot be caught by replay, and TESTING.md 'a recipe replays a run from that directory alone' is met only for the judging half. Also: replay does not check artifact completeness (artifacts::gaps lives in remus-rig), and a whitespace-only difference prints two identical-looking texts. Naming: the command re-judges, it does not re-run; TESTING/PRD say 'replay'/'reproduce' (re-running = remus-rig scenario <params scenario> --seed <schedule seed>). Builds on TASK-0032 (pure summariser).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Replay recomputes first-reply-after-kill and emitted-after-kill from the run's pcaps with the same pure summariser the rig uses and reports any difference from rig.log, naming the line
- [ ] #2 A tampered pcap in a copy of a journey directory makes replay fail with that reason (test)
- [ ] #3 Replay reports missing TESTING.md artifact fields, or the docs state precisely what replay does and does not cover
- [ ] #4 A difference only in whitespace is shown visibly (e.g. a line diff)
<!-- AC:END -->
