---
id: TASK-0100
title: 'PoC-H: lz4 decode on the standby sits before the ack'
status: To Do
assignee: []
created_date: '2026-12-14T01:22:32Z'
updated_date: '2026-12-14T22:20:56Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 99000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The receiver decodes xlz4 pages against its RAM file before the commit, so redo stays an idempotent copy; the decode time is in the ack path (hold). A committed encoded record would need its base kept to stay redo-safe. Revisit only if decode time shows in hold on a real link. From TASK-0077.
<!-- SECTION:DESCRIPTION:END -->
