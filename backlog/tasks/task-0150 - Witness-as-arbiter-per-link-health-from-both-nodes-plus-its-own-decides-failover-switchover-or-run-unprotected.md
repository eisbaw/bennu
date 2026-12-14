---
id: TASK-0150
title: >-
  Witness as arbiter: per-link health from both nodes plus its own, decides
  failover, switchover or run-unprotected
status: To Do
assignee: []
created_date: '2026-12-14T23:03:08Z'
labels:
  - mvp
  - availability
dependencies:
  - TASK-0148
priority: high
ordinal: 148000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner design (2026-12-15): primary and standby each send the witness periodic stats on their pairwise link (heartbeat loss, gaps, ack progress, oldest held frame age on the primary); the witness adds its own view of witness<->primary and witness<->standby. Seeing all three edges, it decides: (a) primary<->standby sick, both witness links good: the replication link is the problem, swapping would not help (same link) -> primary runs unprotected for now (stops holding output, a term bump bars the standby from claiming), re-protect when the link heals; (b) witness<->primary sick, witness<->standby good: fail over (existing claim/fence path); (c) witness<->standby sick: primary unprotected (standby lost, TASK-0136); (d) primary's external connectivity worse than the standby's (client-side reachability reported by the nodes or a gateway probe; TASK-0132): planned switchover (separate task). Replaces 'missed heartbeat => claim' as the only decision path; the kernel probe stays as one input. Needs hysteresis (minimum dwell, margin) so a flapping link cannot ping-pong roles, and fails closed: no witness decision => no role change, primary keeps holding. Limit: the single-host rig shares one kernel, so it tests the decision logic with per-link weather, not real asymmetric networks.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Burst loss on the replication link (weather, 8 runs): no needless failover and no 10 s stall; the witness logs decision (a); output-commit and never-two-emitters hold (checker PASS)
- [ ] #2 Outage of witness<->primary with the replication link good, and the reverse: decisions (b) and primary-serves respectively, as declared
- [ ] #3 Flapping link: role changes bounded by the hysteresis (count per minute stated and checked)
- [ ] #4 Planted 'witness ignores the standby's report' leads to a needless failover under burst loss, shown red then green
<!-- AC:END -->
