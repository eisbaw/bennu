---
id: TASK-0155
title: >-
  Live seed: passes until the dirty set is small, not a fixed count; first-cut
  pause bounded on a slow link
status: To Do
assignee: []
created_date: '2026-12-14T23:27:26Z'
labels:
  - mvp
  - perf
dependencies: []
priority: medium
ordinal: 152000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-15 (code read of supervisor.rs live_seed; not run). --live-seed N runs exactly N passes; the first cut then ships whatever the last pass left dirty with the guest stopped. Measured only on veth at about 200 MB/s (pass 2 takes 10-36 ms, first-cut pause 4-16 ms at 8 GiB). On a real link pass 1 takes bytes/bandwidth (160 MB at 1 Gbit about 1.3 s, at 100 Mbit about 13 s), the guest dirties RAM for all of it, pass 2 carries that, and the stopped first cut carries what the guest wrote during pass 2: with N fixed at 2 the pause grows with the link's slowness and the guest's write rate, unbounded. A guess for scale (writer workload, 100 Mbit): a first-cut pause of hundreds of ms. Change: repeat passes while the returned dirty count is above a threshold and shrinking, cap the count, and log the reason the loop ended; --live-seed N stays as the cap. Applies to first protection and every re-protection (TASK-0138).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 fused-kv-m8192 live seed on a link shaped to 1 Gbit and to 100 Mbit with the writer running, 3 runs each: first-cut pause before (2 passes) and after; after is within 3x the steady pause p50 or the run names why it did not converge
- [ ] #2 poc-c-live-seed-oracle still equal with the converging loop (the existing oracle and skip-pass plant unchanged)
<!-- AC:END -->
