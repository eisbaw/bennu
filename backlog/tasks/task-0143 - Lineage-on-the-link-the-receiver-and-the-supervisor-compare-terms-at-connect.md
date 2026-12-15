---
id: TASK-0143
title: 'Lineage on the link: the receiver and the supervisor compare terms at connect'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:19:45Z'
updated_date: '2026-12-15T05:36:31Z'
labels:
  - mvp
dependencies: []
priority: high
ordinal: 141000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD invariant 6 says checkpoints carry a leadership term and a former primary can never overwrite the promoted lineage. The batch header has epoch and parent only; the term lives in the witness and in the detector's claim. A receiver started for a rejoin begins at generation 0 with no notion of whose stream it accepts (TASK-0116 known gaps). Today a fenced old primary cannot reach it only because its supervisor exited and its links are cut. Add one hello line per connection: the supervisor states the term it serves under and the receiver the term it knows; a supervisor with an older term than the receiver's is refused (it lost the lease), a receiver with a newer term than the supervisor's makes the supervisor stop and hold. The seed and the first batch are accepted only after it.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Planted on the rejoin journey: the old primary's supervisor (term T) reconnects to the rejoined standby's receiver (term T+1) after the heal: refused naming both terms, nothing written to the RAM file; red (accepted) then green
- [x] #2 Unit: hello parse and the two refusals
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Minimal: one hello line per replication connection. Supervisor with a term sends 'hello <T>'; the receiver judges it against its own term (detector's --term): older sender refused (stale-term sender), newer sender refused (stale-term standby, resync), equal accepted; replies 'hello <T>' or 'refused <why>' and a refusal ends the receiver non-zero before anything is read into the RAM file. The supervisor refuses any reply but 'hello <its term>'. Pure judge in delta.rs, loopback test that bites. Rejoin receiver has no term yet (no detector): accepts any hello; noted as a gap.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): high. With run-unprotected on by default (TASK-0136, --unprotected-after 1000) the term bump at the witness is the only thing between a stale standby and a promotion onto state the primary has since released past. The same must hold on the replication stream: a primary at term T+1 that reconnects after the link heals must not resume shipping deltas onto a standby at term T that stopped at an old generation (it needs a seed), and that standby must not accept them. The hello in this task is that check; do it with or right after TASK-0136.

Landed (branch task-0143-term-hello, f38bdd2): one hello line per replication connection, 'hello <T>' -> 'hello <T>' | 'refused <why>' (wire doc in delta.rs). Equal terms only: older sender = 'stale-term sender', newer sender = 'stale-term standby ...: resync needed' (that is the guard for TASK-0136: a primary that went sole at T+1 can never continue a T standby). A refusal ends the receiver non-zero at once, detector or not, before anything reaches the RAM file or the store; the supervisor ends on any answer but its own term. Test that bites: receiver::tests::a_hello_of_another_term_is_refused_before_any_write (loopback serve at term 2 with a batch following each hello; red with judge_hello mutated to accept any term). Gate: just e2e exit 0, 589 s wall. Not done: AC1, the planted rejoin reconnect: the rejoin receiver runs without a detector and so has no term (it takes any hello). It needs a --term of its own (the new primary's) before that plant can bite; left for the re-protection work (TASK-0134/0138). A stale sender also ends the receiver instead of waiting for the rightful one (one connection per receiver, as before).

AC1 (TASK-0138 branch): the re-protection journey stands in for the rejoin journey. A node that comes up as standby takes the current term from the witness's lease (receive --term lease, witness 'lease' request). Planted reprotect-stale-hello: after the primary went sole at term 2, its re-protection hello carries term 1; the new standby answers 'hello-refused stale-term sender 1, receiver 2', exits 1, RAM file all zero (3 of 3). Red: with the new standby keeping its old term 1 (mutant: no --term lease) the stale hello was accepted and a seed committed (receiver.log 'hello 1', 'committed 18 pages 5374'; target/rp-red). Green: reprotect-cycles, hello of the lease's term accepted, 3 re-protections.

AC1 met by the reprotect-stale-hello plant (merge e75c6d5); both ACs met.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Term hello per replication connection; a standby takes the current term from the witness's lease; a stale sender is refused naming both terms before any write (reprotect-stale-hello, red with the old term kept).
<!-- SECTION:FINAL_SUMMARY:END -->
