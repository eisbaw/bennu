---
id: TASK-0150
title: >-
  Witness as second detector: a claim needs the witness's own silence from the
  holder
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-14T23:03:08Z'
updated_date: '2026-12-15T01:15:56Z'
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
Owner design, restructured after the MPED review (PRD decision 15). The primary's heartbeat also goes to the witness; the witness keeps one in-memory last-heard time for the holder. The standby asks the witness BEFORE stop_acks (as the answered ICMP probe does today, else every refusal costs a standby, TASK-0093); the witness grants a non-holder only if it has itself not heard the holder within the timeout, fencing first as before. Pure decide(lease, request, holder_heard_age). No stats stream, no loss windows, no witness-pushed decisions. Judge only by arrival time on the witness's own clock. If one thread sends both heartbeats, a sender stall silences both detectors (TASK-0110): use two senders or state the limit. The witness must sit in a third failure domain (PRD).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The primary's heartbeat also reaches the witness; the standby asks the witness before stopping acks. weather-burst (time-clocked per TASK-0153), 8 runs: no fence, no promotion, kept PASS; the witness log gives the holder's last-heard age for each refusal
- [ ] #2 Pure decide(lease, request, holder_heard_age) unit-tested over the full table; a witness that hears nobody refuses everything
- [ ] #3 partition-primary-witness-cut and partition-witness-killed stay 'primary serves on'; partition-qemu-dies and every weather-*-kill row stay PASS
- [ ] #4 Primary isolated (replication and witness links cut, client link up): fenced failover, PASS
- [ ] #5 Kill -> promoted on a clear link within 20 ms of today's range
- [ ] #6 Planted 'witness grants on the claim alone': needless failover under weather-burst, red then green
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Supervisor: a second heartbeat sender (own thread and socket, shared liveness query) to the witness's address (UDP). 2. Witness: UDP listener keeps per-node last-alive (arrival minus reported QEMU stall) on its own clock; pure decide(lease, claim, holder_heard_age, timeout); refuses with the age. 3. Standby: on a timeout or a reported QEMU stall, claim while still applying; refused or no answer: keep applying, re-arm from the witness's last-heard; granted: stop acks, prepare, cont. ICMP probe dropped from the detector (pinger keeps probe.rs). 4. Partition journeys cut replication and witness links together; outage weather cases become ride-outs; supervisor-blip refusal journey replaces the supervisor stall. 5. Plant grant-on-claim (red then green). 6. Runs per AC, e2e.
<!-- SECTION:PLAN:END -->
