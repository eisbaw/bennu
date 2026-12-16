---
id: TASK-0176
title: Restarted primary node holding the lease boots a fresh guest
status: To Do
assignee: []
created_date: '2026-12-16T04:07:03Z'
labels:
  - mvp
  - safety
dependencies: []
priority: high
ordinal: 172000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found in TASK-0139. node::decide makes a node primary whenever the lease names it, and serve_primary boots a fresh guest. A node whose agent was restarted (systemd Restart=on-failure) while the witness still names it (its standby not yet promoted, or the witness unreachable from the standby) boots an empty guest as primary under the old term: the replicated state on the standby is then either taken over by a failover racing it or overwritten by a re-seed from the empty guest, and a client connection may see a RST from the fresh guest. Mitigation today: RestartSec=5 in bennu-node.service, longer than a failover, so the lease has moved by the time it restarts. Not a guarantee: with the witness unreachable from the standby there is no failover and the restart boots fresh. Design a rule (e.g. a node only boots a fresh guest under a term it was never protected in, recorded by the witness), and a journey that restarts the primary node at once.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A journey restarting the primary node immediately after its supervisor is killed never boots a second guest while the standby holds the state (checker PASS, no fresh-guest RST)
<!-- AC:END -->
