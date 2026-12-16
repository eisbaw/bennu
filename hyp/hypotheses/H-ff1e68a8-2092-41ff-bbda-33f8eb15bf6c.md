---
id: H-ff1e68a8-2092-41ff-bbda-33f8eb15bf6c
title: Under a memory-heavy guest most of the remaining throughput loss is KVM dirty logging (a write-protect fault per page re-dirtied after each clear; this host has no PML), not the cut pause
tags:
- bench
- perf
archived: false
created_at: 2026-12-16T13:40:06.296282162+00:00
updated_at: 2026-12-16T13:40:06.296290494+00:00
kind: hypothesis
scope: E5-2697 v2 (kvm_intel pml=N), bench mem<N>, fork 7b8d59d
assumptions: ''
lifecycle: draft
untestable_reason: ''
---
measure-bg-mem512-m1024 after the parallel copy: guest stopped 7-8 % of the window, yet 32-34 % fewer MB/s than unprotected. Inferred: about 131k pages re-dirtied per cut at 0.8 cuts/s, at 2-3 us per fault, is the missing 25 points. Not measured directly.