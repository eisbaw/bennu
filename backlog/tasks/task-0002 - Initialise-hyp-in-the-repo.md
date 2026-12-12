---
id: TASK-0002
title: Initialise hyp in the repo
status: Done
assignee: []
created_date: '2026-12-12T22:35:02Z'
updated_date: '2026-12-12T23:22:22Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0001
ordinal: 2000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Backlog vs hyp split (PRD 'Backlog vs hyp'). Run hyp init with the Claude agent skill so spikes can record hypotheses and evidence.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 hyp/ exists and is committed; hyp status runs clean
- [x] #2 hyp agent skill installed for Claude; CLAUDE.md still points to PRD.md first
<!-- AC:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
hyp init --agents claude: hyp/ created, skill at .claude/skills/hyp/SKILL.md; hyp status clean (0 hypotheses) before prior-art observations were added. CLAUDE.md unchanged and still requires PRD.md first.
<!-- SECTION:FINAL_SUMMARY:END -->
