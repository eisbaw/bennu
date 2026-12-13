---
id: TASK-0088
title: 'Eval: one simple comparison table across candidates'
status: To Do
assignee: []
created_date: '2026-12-13T22:05:03Z'
updated_date: '2026-12-13T22:09:37Z'
labels:
  - infra
  - wave-4
dependencies:
  - TASK-0080
ordinal: 87000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner: no harness overengineering. Keep it minimal: reuse the existing measurement recipes (poc-policies / poc-soak / poc-silence reports). A small recipe or script runs each candidate setting on the txn and RAM-writer workloads (plus the realistic writer from TASK-0087 once it exists), about 3 seeds, and prints one markdown table: pause, hold, kill -> next reply, bytes/s. Domination is judged by reading the table; there is no framework, no config schema and no automated Pareto logic. Commit the table under eval/ with the commit hash and host load.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 One command prints the markdown table for the current candidates; the table is committed under eval/
<!-- AC:END -->
