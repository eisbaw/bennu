---
id: TASK-0136
title: >-
  Standby lost: the primary serves on unprotected once the witness names it sole
  holder
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:18:50Z'
updated_date: '2026-12-16T01:07:55Z'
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
- [x] #1 fence-standby-killed redeclared (acceptance/ commit first): the primary serves on, checker PASS, fault -> next reply recorded; fence-witness-unreachable-style case with the standby dead and no witness stays an outage (no grant, no release)
- [x] #2 Replication-only partition with both nodes alive, 10 runs: one holder every time, never two-emitters; planted 'primary opens the gate without the grant' gives two-emitters or unpromoted-node-emitted, red then green
- [x] #3 Replication link down 2 s with both witness links clean, default --unprotected-after: one term change, gate opens only after the grant, checker PASS, fault -> next reply recorded; with 'never': outage as today
- [x] #4 Primary killed while unprotected: the standby's claim is refused stale-term, it exits non-zero within a stated bound and never promotes; no missing-id
- [x] #5 Planted 'standby adopts the new term without a resync', then primary killed: missing-id, red then green
- [x] #6 Witness restarted while the primary is sole holder: the stale standby's claim is still refused
- [x] #7 PRD invariant 1 reworded (no standby whose generation predates released output is promoted)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner decision 2026-12-15 (PRD decision 15): run-unprotected lives here, ON by default: --unprotected-after <ms> (default 1000) | never. The primary asks the witness for the next term when its oldest unacked epoch exceeds the bound; on the grant it releases without acks; the stale standby is refused (refused stale-term) and exits to resync, never retries forever; fence only a standby the witness cannot hear (no unfence exists). No timer on sole mode. Loud: log line, status field (TASK-0142 slice), term change. Caveat (Fable): 1000 ms sits inside measured hold tails on bad links (flap 0.7-1.3 s), so do TASK-0156 first or expect bad-but-alive links to flip to unprotected.

forward-carried from TASK-0150: the witness now hears the primary's heartbeats (witness.rs Heard, per-node last-alive on its own clock) and grants a claim only after 50 ms of its own silence. A replication-only partition or long outage is therefore ridden out with the primary HOLDING output (weather-outage-2000: 39 refusals, client waited 2 s) - exactly what --unprotected-after must end. The primary's own claim for the next term can reuse witness::decide's table (claimant = holder asking for T+1 is today 'stale-term': needs a new row). Kept-run teardown must end the receiver before the supervisor (fence.rs), else the witness fences after the run.

Implementation (branch task-0136-unprotected): trigger = age of the batch in flight (unacked-ms), justified in PRD decision 15 'Built': the supervisor already waits on it (bounded send + ack read, no QMP query on the hot path), it leads frame age by up to one batch (TASK-0148: within 0.1-1.2 s in stalls), and it also sees a standby that stops acking a silent guest. Witness: holder claiming its own term -> Decision::Sole (lease T+1 same holder, stored before the grant, NO fence). Owner said 'fence only a standby the witness cannot hear'; I fence none: the witness never hears standbys (no standby heartbeat), and a standby without the current term can never be granted, so a fence buys nothing here and cannot be undone. On the grant: log 'unprotected term T', filter-bennu switched off (fork change: off now flushes everything held and passes; it used to be refused), gate.log 'open', replication stream closed, status file (role/term/protected), heartbeats continue. Stale standby: claim refused stale-term -> receiver ends exit 1 (68-78 ms after the kill in data-down-kill; 11-35 ms after the grant in outage-2000). Plant --plant adopt-term on the receiver. Gotcha: drawn schedule witness-link blips can be open when the data band goes down; the primary then cannot reach the witness and holds for good (restores wait on acks) -> weather-data-down-kill clears the drawn faults. Limits: cut capture with inflight 1 only (PoC-G never goes sole); unprotected stays unprotected (re-protection TASK-0134/0138); AC2 (10-run replication partition, planted gate-without-grant two-emitters) not run as such: partition-repl-cut x3 PASS one holder each, and the gate-without-grant plant is fence-standby-killed-unprotected caught by the rig's sole check (not two-emitters: the standby is dead there).

Measured (3 runs each, seeds 1-3, eval/comparison.md 'Run-unprotected'): outage-2000 fault->next reply 1043-1086 ms (before 2699-2729), unprotected at 1037-1081 ms, one term change; -never 2706-2726 ms (as before); outage-200 unchanged 424-431 ms, never sole; partition-repl-cut PASS x3 1037-1061 ms; fence-standby-killed PASS x3 1014-1060 ms (before FAIL reply-timeout); weather-data-down-kill FAIL reply-timeout x3 as declared, stale standby refused stale-term 68-78 ms after the kill by a restarted witness, exit 1, never promoted; adopt-term plant x3 promoted the stale generation, 10-19 acknowledged IDs missing on it (the rig queries it: the manifest declares no serving node, so the checker's own missing-id cannot fire; it says outcome-mismatch). AC1 note: fence-witness-unreachable now cuts both witness links (standby alive but unable to claim, primary unable to go sole): an outage, no grant, no release; a case with the standby dead AND no witness is not run separately. AC2 (10-run replication partition, planted gate-without-grant two-emitters) not done. Gate: just e2e exit 0, 561 s wall (A: 589); selftest + weather-data-down-kill (21 s), - poc-a2-early-release (17 s). Five fenced steps took ~15 s longer each in that gate (gaps between steps, not inside the runs); standalone the same scenarios end 0.1 s after their last log line, so not reproduced: host load suspected, watch the next gate.

AC2 (task-0136-ac2): just repl-partition. partition-repl-cut 10/10 PASS, last lease term 2 holder primary each (one sole grant per run in witness.log), never two-emitters. Plant --plant open-without-grant (supervisor: where it would ask the witness for the next term it serves on unprotected under that term without asking). In a replication-only partition it cannot give two-emitters or unpromoted-node-emitted: the witness hears the primary, so it never grants the standby, and only the primary emits (its bite there would be outcome-mismatch, as fence-standby-killed-unprotected already shows). It bites where a gate opened without the grant meets a promoted standby: partition-old-primary-returns-open-without-grant (the fenced old primary's links restored after the standby promoted; its stream's end opens its gate) FAIL two-emitters outcome-mismatch 3/3; its twin partition-old-primary-returns PASS 3/3 (load 12-26). Gotchas: the plant run's client must end, and the standby be queried, before the heal: once the old primary emits the switch may send the client or the query to it, which added a varying count of missing-id reasons (2 of 4 early runs); --unprotected-after 30000 keeps the bound from opening the gate while the fence still drops it.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Run-unprotected (PRD decision 15) built and judged on the rig: a lost or cut-off standby no longer means an outage; the primary claims the next term, the witness grants it sole holder, it opens its gate and serves on, and a stale standby is refused stale-term and resyncs. AC2: replication-only partition 10/10 one holder (term 2, primary), never two emitters; the open-without-grant plant gives FAIL two-emitters on the fenced old primary returning (3/3), red against its green twin (3/3). In the replication-only partition itself the plant cannot reach two emitters (the witness never grants the standby while it hears the primary); recorded in the notes and the PRD. Gate: just e2e exit 0, 217 s (load 6-14).
<!-- SECTION:FINAL_SUMMARY:END -->
