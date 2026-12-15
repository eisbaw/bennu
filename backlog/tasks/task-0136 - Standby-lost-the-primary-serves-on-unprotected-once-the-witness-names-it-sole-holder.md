---
id: TASK-0136
title: >-
  Standby lost: the primary serves on unprotected once the witness names it sole
  holder
status: To Do
assignee: []
created_date: '2026-12-14T22:18:50Z'
updated_date: '2026-12-15T02:01:59Z'
labels:
  - mvp
dependencies:
  - TASK-0150
priority: high
ordinal: 134000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD open decision 2: 'There is no unprotected mode', degrade parked. Today a dead or cut-off standby is an outage with both the guest and its clients healthy (partition matrix: fence-standby-killed, FAIL reply-timeout by declaration): the supervisor exits on the broken link and the gate holds forever. A two-host deployment cannot take the service down for a standby reboot. Symmetric to the standby's claim: on a lost replication link (or a standby that stops acking for a bound) the primary's supervisor claims the next term at the witness; the witness fences the standby (it must never promote on a stale generation), records the primary as sole holder, and only on that grant the supervisor opens the gate and keeps running the guest, reporting 'unprotected'. On a replication-only partition both sides claim; the witness serves claims one at a time, so exactly one wins and the other is fenced. The primary stays unprotected until a standby is seeded again (TASK-0134 and the re-protection task).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 fence-standby-killed redeclared (acceptance/ commit first): the primary serves on, checker PASS, fault -> next reply recorded; fence-witness-unreachable-style case with the standby dead and no witness stays an outage (no grant, no release)
- [ ] #2 Replication-only partition with both nodes alive, 10 runs: one holder every time, never two-emitters; planted 'primary opens the gate without the grant' gives two-emitters or unpromoted-node-emitted, red then green
- [ ] #3 Replication link down 2 s with both witness links clean, default --unprotected-after: one term change, gate opens only after the grant, checker PASS, fault -> next reply recorded; with 'never': outage as today
- [ ] #4 Primary killed while unprotected: the standby's claim is refused stale-term, it exits non-zero within a stated bound and never promotes; no missing-id
- [ ] #5 Planted 'standby adopts the new term without a resync', then primary killed: missing-id, red then green
- [ ] #6 Witness restarted while the primary is sole holder: the stale standby's claim is still refused
- [ ] #7 PRD invariant 1 reworded (no standby whose generation predates released output is promoted)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner decision 2026-12-15 (PRD decision 15): run-unprotected lives here, ON by default: --unprotected-after <ms> (default 1000) | never. The primary asks the witness for the next term when its oldest unacked epoch exceeds the bound; on the grant it releases without acks; the stale standby is refused (refused stale-term) and exits to resync, never retries forever; fence only a standby the witness cannot hear (no unfence exists). No timer on sole mode. Loud: log line, status field (TASK-0142 slice), term change. Caveat (Fable): 1000 ms sits inside measured hold tails on bad links (flap 0.7-1.3 s), so do TASK-0156 first or expect bad-but-alive links to flip to unprotected.

forward-carried from TASK-0150: the witness now hears the primary's heartbeats (witness.rs Heard, per-node last-alive on its own clock) and grants a claim only after 50 ms of its own silence. A replication-only partition or long outage is therefore ridden out with the primary HOLDING output (weather-outage-2000: 39 refusals, client waited 2 s) - exactly what --unprotected-after must end. The primary's own claim for the next term can reuse witness::decide's table (claimant = holder asking for T+1 is today 'stale-term': needs a new row). Kept-run teardown must end the receiver before the supervisor (fence.rs), else the witness fences after the run.
<!-- SECTION:NOTES:END -->
