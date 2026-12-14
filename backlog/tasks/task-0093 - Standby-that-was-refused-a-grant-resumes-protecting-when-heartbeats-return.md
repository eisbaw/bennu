---
id: TASK-0093
title: Standby that was refused a grant resumes protecting when heartbeats return
status: To Do
assignee: []
created_date: '2026-12-13T23:53:05Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 92000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. A detector whose claim is refused or cannot reach the witness keeps the apply lock and retries forever: it never acks again, even if the heartbeats come back (a transient witness or replication blip becomes a permanent outage of the primary's output). Fail-closed is correct for safety; liveness needs a way back (release the lock when heartbeats resume and no grant was taken), or a reseed (wave-4 re-protect).
<!-- SECTION:DESCRIPTION:END -->
