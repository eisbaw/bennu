---
id: TASK-0150
title: >-
  Witness as second detector: a claim needs the witness's own silence from the
  holder
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T23:03:08Z'
updated_date: '2026-12-15T02:11:30Z'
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
- [x] #1 The primary's heartbeat also reaches the witness; the standby asks the witness before stopping acks. weather-burst (time-clocked per TASK-0153), 8 runs: no fence, no promotion, kept PASS; the witness log gives the holder's last-heard age for each refusal
- [x] #2 Pure decide(lease, request, holder_heard_age) unit-tested over the full table; a witness that hears nobody refuses everything
- [x] #3 partition-primary-witness-cut and partition-witness-killed stay 'primary serves on'; partition-qemu-dies and every weather-*-kill row stay PASS
- [x] #4 Primary isolated (replication and witness links cut, client link up): fenced failover, PASS
- [x] #5 Kill -> promoted on a clear link within 20 ms of today's range
- [x] #6 Planted 'witness grants on the claim alone': needless failover under weather-burst, red then green
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Supervisor: a second heartbeat sender (own thread and socket, shared liveness query) to the witness's address (UDP). 2. Witness: UDP listener keeps per-node last-alive (arrival minus reported QEMU stall) on its own clock; pure decide(lease, claim, holder_heard_age, timeout); refuses with the age. 3. Standby: on a timeout or a reported QEMU stall, claim while still applying; refused or no answer: keep applying, re-arm from the witness's last-heard; granted: stop acks, prepare, cont. ICMP probe dropped from the detector (pinger keeps probe.rs). 4. Partition journeys cut replication and witness links together; outage weather cases become ride-outs; supervisor-blip refusal journey replaces the supervisor stall. 5. Plant grant-on-claim (red then green). 6. Runs per AC, e2e.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Built: second heartbeat sender (supervisor --witness-heartbeat, own thread+socket, shared liveness query); witness UDP listener keeps per-node last-alive = arrival - reported QEMU stall (a hung QEMU's supervisor does not keep it alive); witness::decide(lease, claim, holder_heard_age, timeout), 50 ms (--holder-timeout-ms), refusal carries 'age-us N'; standby claims while applying (drain -> probe -> witness), refusal/no answer keeps applying and re-arms from now - age; grant -> stop_acks -> prepare -> cont. Probe KEPT in front: without it 1/3 partition-primary-witness-cut runs at load ~85 failed over (both sender threads stalled 30-52 ms together; a witness cut off from the primary refuses nothing). Gotchas: (1) teardown race: kept runs killed the supervisor under a live detector; with no answered probe the witness fenced 0.5-1.3 s after the run (6/8 burst-t runs, 1 INVALID) - journey now kills the receiver first. (2) Partitions now cut primary-repl + primary-wit; a repl cut alone is a ride-out (primary holds output). (3) prepare no longer overlaps the claim: grant->cont 6-24 ms vs 4-9. (4) Regrant answers the grantee's retry whatever was heard (AC#2 'refuses everything' holds for new grants). (5) A restarted witness has heard nobody: refuses until the holder's next heartbeat (fail closed; dead holder + witness restart = outage). Results in eval/comparison.md (TASK-0150 section).

Gate: nix develop -c just e2e exit 0, 581 s wall (selftest steps 443.5 s), load 80-90. No e2e journey added or removed. AC#3 weather-*-kill rows: 1 run per condition (clear-kill 3), not 3 each.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Witness as second detector: second heartbeat sender to the witness; witness per-node last-alive on its own clock; pure decide(lease, claim, heard_age, timeout) with full-table tests; standby claims before stop_acks and keeps applying on refusal. Probe kept in front of the witness (without it, sender stalls failed over a live primary whose witness link was cut). Partitions cut repl+witness; replication outages ride out. burst-t 8/8 ride-out (master 3/8), grant-on-claim plant red 5/6 then green, kill->promoted 75-82 ms vs 76-85 interleaved master.
<!-- SECTION:FINAL_SUMMARY:END -->
