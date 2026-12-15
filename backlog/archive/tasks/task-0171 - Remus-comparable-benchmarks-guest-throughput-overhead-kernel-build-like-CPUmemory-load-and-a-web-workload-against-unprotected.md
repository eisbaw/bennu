---
id: TASK-0171
title: >-
  Remus-comparable benchmarks: guest throughput overhead (kernel-build-like
  CPU+memory load) and a web workload, against unprotected
status: To Do
assignee: []
created_date: '2026-12-15T21:06:00Z'
labels:
  - eval
  - perf
dependencies: []
priority: high
ordinal: 168000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner asked how Bennu compares with the original Remus (Xen, NSDI'08). We have pause, hold, bandwidth and failover numbers but no guest throughput overhead on the workloads Remus reported: a kernel compile (CPU and memory heavy, little output) and SPECweb-like web serving (latency sensitive), at 1 GiB guest RAM as in the paper. Measure wall time or throughput protected vs unprotected on the default design (and with a 25 ms periodic policy as a Remus-like reference point), plus client latency for the web load. Cite the paper's own figures next to ours from the paper itself (fetch it; do not quote from memory), and state the hardware gap (2008 vs this host) plainly.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Table in eval/comparison.md: build-like workload wall time and web throughput/latency, unprotected vs Bennu default vs a 25 ms periodic reference, 1 GiB guest, ~3 runs; Remus's published numbers beside them with the source and caveats
<!-- AC:END -->
