---
id: TASK-0115
title: Scale sweep (RAM, vCPUs) and re-check that KVM's dirty ring needs PML
status: To Do
assignee: []
created_date: '2026-12-14T06:25:33Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 114000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). All numbers are 128 MiB, 1 vCPU. Sweep RAM to 8-16 GiB and vCPUs to 4-8 on the fused path: bitmap sync and scan are O(RAM), register sync is per vCPU, the xlz4 shadow doubles RAM. Separately, Fable believes KVM's dirty ring works on write-protect faults and uses PML only as an accelerator, so the PRD's reason for not using it may be wrong. Also price write-protect faults with perf kvm stat. Risk: multi-vCPU dirty coverage is untested (PRD pitfall); correctness failures may come first, which is worth knowing too.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 fused-kv at a few RAM/vCPU points (at least 8 GiB, 4 vCPUs): pause p50 vs RAM and vCPUs in eval/comparison.md, oracle PASS or the failure recorded
- [ ] #2 Boot with -accel kvm,dirty-ring-size=4096 on this host: accepted or refused, recorded; PRD premise corrected if wrong
<!-- AC:END -->
