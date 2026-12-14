---
id: TASK-0094
title: Witness lease on stable storage; measure its sync cost
status: To Do
assignee: []
created_date: '2026-12-13T23:53:06Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 93000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. The rig keeps the witness's lease on a tmpfs: it survives a witness process restart (shown in fence-partition), not a host power loss. On the dev host's ZFS the stage+fsync+rename+dir-fsync pair added ~200 ms between fence and grant. A real witness must sync to stable storage; measure that cost on the lab witness (TASK-0012) and keep it out of the takeover budget or bound it.
<!-- SECTION:DESCRIPTION:END -->
