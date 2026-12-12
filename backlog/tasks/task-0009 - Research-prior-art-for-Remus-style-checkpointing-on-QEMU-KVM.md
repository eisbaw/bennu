---
id: TASK-0009
title: 'Research: prior art for Remus-style checkpointing on QEMU/KVM'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:28Z'
updated_date: '2026-12-12T22:42:07Z'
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
- [ ] #1 docs/prior-art.md lists each prior effort with sources: what it did, why it was not merged or maintained, what we can reuse or must avoid
- [ ] #2 Claims not verified against source code are recorded as hyp observations, not stated as fact in the doc
<!-- AC:END -->
