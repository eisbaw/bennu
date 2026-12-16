---
id: H-cf03e4d5-dfc3-4f5c-a6bb-e16e5e698ce0
title: 'The standby''s device-state load tail at promotion (migrate-incoming -> paused over 100 ms at host load ~80-100) is CPU starvation: run-queue wait of the standby QEMU''s main thread plus the receiver''s polling thread covers most of it, not QEMU work, page faults or blocking'
tags:
- TASK-0173
- promotion
- perf
archived: false
created_at: 2026-12-16T01:46:58.862485222+00:00
updated_at: 2026-12-16T01:46:58.862492672+00:00
kind: hypothesis
scope: local rig, debug build, 128 MiB 1-vCPU guest, shared 48-CPU host at load 50-100
assumptions: ''
lifecycle: draft
untestable_reason: ''
---
Corpus before any change: 1667 self-promoted lines in target/ (2026-12-14..16, mixed scenarios, e2e 4-wide): incoming->loaded p50 10.1, p90 59.8, p99 110.4, max 370.8 ms. TASK-0173 quotes 370-520 ms at load ~100+. Measure: per-thread schedstat (on-CPU, run-queue wait) and minflt/majflt of every standby QEMU thread and the receiver's own thread, sampled right before migrate-incoming and at paused.