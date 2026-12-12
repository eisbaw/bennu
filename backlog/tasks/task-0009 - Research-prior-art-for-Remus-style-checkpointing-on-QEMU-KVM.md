---
id: TASK-0009
title: 'Research: prior art for Remus-style checkpointing on QEMU/KVM'
status: Done
assignee: []
created_date: '2026-12-12T22:35:28Z'
updated_date: '2026-12-12T23:22:23Z'
labels:
  - research
  - wave-1
dependencies:
  - TASK-0002
ordinal: 9000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Before building, find what exists and why it stalled: upstream COLO status and maintenance, QEMU micro-checkpointing (MC) patches, Kemari, any KVM Remus ports, block replication and filter-buffer history. Desk research. Timebox: 1 day.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 docs/prior-art.md lists each prior effort with sources: what it did, why it was not merged or maintained, what we can reuse or must avoid
- [x] #2 Claims not verified against source code are recorded as hyp observations, not stated as fact in the doc
<!-- AC:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Desk research by a research subagent against QEMU v11.2.0-rc4 sources, list archives and papers; condensed into docs/prior-art.md with [V]/[S]/[R] marks per claim. Unverified (code-reading-only or recollection) claims recorded as hyp observations E-2e08368e, E-ea7492ca, E-a66bdb57, E-b517bf0f, E-b1aefa59. Key results: COLO can't keep the secondary paused without patching; filter-buffer unusable as gate; sch_plug+IFB usable as PoC gate with one epoch in flight; cut order device-save then dirty-sync. Gaps: MC abandonment reason unsourced; Phantasy/HERE/NiLiCon read at abstract level.
<!-- SECTION:FINAL_SUMMARY:END -->
