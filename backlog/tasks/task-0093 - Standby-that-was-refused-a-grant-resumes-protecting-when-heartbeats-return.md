---
id: TASK-0093
title: Standby that was refused a grant resumes protecting when heartbeats return
status: To Do
assignee: []
created_date: '2026-12-13T23:53:05Z'
updated_date: '2026-12-14T05:12:10Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0109: acks now stop through a sticky flag set under the apply lock (receiver::stop_acks), not through holding the lock; the main loop refuses a batch after it ('refused <E> acks-stopped') and ends the replication stream. A way back means clearing that flag on purpose (only while no grant was taken), and the primary must reconnect (the stream ended). Also: the detector now expires only on an empty socket (late heartbeats count as heard).
<!-- SECTION:NOTES:END -->
