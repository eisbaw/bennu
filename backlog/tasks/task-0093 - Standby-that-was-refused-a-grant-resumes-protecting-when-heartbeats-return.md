---
id: TASK-0093
title: Standby that was refused a grant resumes protecting when heartbeats return
status: To Do
assignee: []
created_date: '2026-12-13T23:53:05Z'
updated_date: '2026-12-14T22:21:02Z'
labels:
  - hardening
  - wave-4
  - parked
  - mvp
dependencies: []
priority: medium
ordinal: 92000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. A detector whose claim is refused or cannot reach the witness keeps the apply lock and retries forever: it never acks again, even if the heartbeats come back (a transient witness or replication blip becomes a permanent outage of the primary's output). Fail-closed is correct for safety; liveness needs a way back (release the lock when heartbeats resume and no grant was taken), or a reseed (wave-4 re-protect).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Journey: detection while the witness is unreachable, then the witness and the heartbeats return: the primary's output resumes without an operator and protection is back (fresh standby, re-seeded); never two emitters
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0109: acks now stop through a sticky flag set under the apply lock (receiver::stop_acks), not through holding the lock; the main loop refuses a batch after it ('refused <E> acks-stopped') and ends the replication stream. A way back means clearing that flag on purpose (only while no grant was taken), and the primary must reconnect (the stream ended). Also: the detector now expires only on an empty socket (late heartbeats count as heard).

Fable backlog refinement 2026-12-14: medium, ACs added. Since TASK-0112 the redo and the device-state load run while the claim is out, so a standby whose claim was refused has spent its one load: there is no way back to applying in that process. The way back is a restart as a fresh standby and a new seed (TASK-0134, TASK-0138); until then the primary holds (or goes sole holder, TASK-0136).
<!-- SECTION:NOTES:END -->
