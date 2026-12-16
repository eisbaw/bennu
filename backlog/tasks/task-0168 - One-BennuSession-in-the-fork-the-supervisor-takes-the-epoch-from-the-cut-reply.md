---
id: TASK-0168
title: >-
  One BennuSession in the fork; the supervisor takes the epoch from the cut
  reply
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:33Z'
updated_date: '2026-12-16T14:48:11Z'
labels:
  - tidy
dependencies: []
priority: medium
ordinal: 165000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. Session state (standby identity, generation base, blocks shipped, last-cut set, countdown, epoch base) is five statics in bennu.c, three in filter-bennu.c, a supervisor mirror (gate::Plug) and a store directory, each with its own reset list; bennu_blocks_shipped doubles as 'a first cut happened'. One struct zeroed by x-bennu-restart, its id echoed in cut replies and the hello; the supervisor stops counting epochs (deletes starting_at, the fatal closed_by_cut/queue_state equality checks, new_session's field list); refuse more unacked cuts than configured. A gate mode switch becomes an epoch boundary so the released watermark only rises and all filters flush.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Re-seed, rejoin and failover-cycles journeys PASS with the supervisor holding no epoch counter of its own; fork has one session struct
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0139/0162: x-bennu-cut and x-bennu-release now take boxed QAPI argument structs (BennuCutArgs, BennuReleaseArgs) so their plant members can be conditional on CONFIG_BENNU_PLANTS; a session id echoed in cut replies goes into BennuCut (a plain member). The rig's plant journeys need the dev build (--enable-bennu-plants).

Scoping stop (orchestrator steer: keep it small, stop if it grows); nothing changed in code. Surface measured by reading: (a) fork migration/bennu.c: session state is bennu_blocks_shipped, bennu_last_cut, bennu_countdown(+_pages), reset by qmp_x_bennu_restart; bennu_tracking/bennu_blocker/bennu_cut_fd are process state and stay static. (b) net/filter-bennu.c: bennu_epoch, bennu_released, bennu_evented are globals; filter_bennu_status_changed lowers bennu_released to bennu_epoch-1 on re-hold, which the AC's 'released watermark only rises / mode switch is an epoch boundary' changes: an output-commit semantics change (gate oracle, FORMATS 'Unprotected frames', poc-c-late-hold) that needs its own plant. (c) QAPI: a session id member in BennuCut (qapi/migration.json, the boxed args per the TASK-0139 note) and in the replication hello (delta.rs). (d) supervisor: gate::Plug's epoch counting is shared with the sch_plug drivers (Tc/Netlink, which do need it); queue mode would stop counting: Plug::starting_at, Gate::closed_by_cut/queue_state's equality checks, Fork::new_session's field list; ~16 Plug call sites outside gate.rs. Fork change => qemu-bennu push + gitlink + full e2e. Proposed split, each its own merge: (1) fork-only: one BennuSession struct in bennu.c reset by x-bennu-restart, no interface change (pure tidy, oracle journeys unchanged); (2) queue-mode supervisor takes the epoch from x-bennu-cut's queue-epoch and keeps no counter (Plug only for sch_plug), refusing more unacked cuts than --inflight; (3) gate mode switch as an epoch boundary (released only rises) with a plant showing the old lowering would be caught; (4) session id echoed in cut replies and the hello, only if (2) leaves a gap that it closes.

Part 1 (fork-only, qemu 3d8dbed): blocks_shipped, last_cut, countdown(+_pages) are one BennuSession in migration/bennu.c, reset in one place (bennu_session_reset, called by x-bennu-restart); tracking, blocker and cut file stay process state; no interface change. Bite of the single reset point: mutant reset-does-nothing -> poc-c-reseed-oracle red (x-bennu-seed-pass refused, 'first cut was taken'); clean green. filter-bennu.c's statics are part 3's (output-commit semantics).

Part 1 gate: just e2e exit 0, 249 s, load 2.8-3.9; release-check OK. Part 2 not started (stopped: it grows): besides Plug/closed_by_cut/queue_state, the supervisor reads gate.filling() at about ten hot-path sites (epoch naming before a cut, held-event comparison in the output trigger, self-check, planted-late-hold, the record of each cut); without a supervisor counter each must take the epoch from QEMU (x-bennu-queue or the last cut reply + 1). grep 'gate.filling()' crates/bennu-rig/src/supervisor.rs. Plan it as its own task with the held-event comparison first.

Part 2 (branch task-0168-queue-epoch, no fork change): behind filter-bennu the supervisor keeps no epoch counter. Driver::Queue carries the filling epoch as QEMU last said it (x-bennu-queue at connect, then each cut's queue-epoch + 1); cut_fork names batch, record and cont by the epoch the cut closed. Removed Plug::starting_at/set_max, Plug's K-deep queue (now Option<u64>, sch_plug only), the closed_by_cut/queue_state equality checks and the adoption in attach/create_queue. Unacked cuts above --inflight: already refused by the pipeline (no cut while K in flight) and judged by the gate oracle; nothing added. Fork::new_session is the standby's RAM/dev base, not an epoch counter: left. Bite: mutant filling = queue-epoch -> poc-d-periodic gate oracle 'gate.log line 12: stop 1 given twice'; poc-c/poc-d-output stop on the output trigger check; clean green. AC journeys poc-c-reseed-oracle, rejoin-delta/full/delta-failover, failover-cycles ok (seed 1). eval fused-txn/kv x3 vs master: pause/hold p50 ranges overlap (load 7-11/48). just e2e exit 0, 255 s, load 4.4-7.2. Gaps: re-seed oracle alone does not see epoch names; pocg-* fail on master too (no ready line), hyp E-a0b49467. hyp H-9bec9c16 supported. Parts 3 and 4 remain.

Part 3 (qemu 7d1ec8c, merge 25fbdef): a gate mode switch is an epoch boundary. Switching filter-bennu off releases and closes the filling epoch E and flushes every filter; switching on changes nothing, so the released watermark only rises (it was lowered to E-1 on re-hold). A re-protected session holds in E+1 and its first cut closes E+1. Gate oracle: an open ends the epoch it closes (FORMATS gate log, Re-protection); a block of the opened epoch is bad-evidence. Supervisor: reads the filling epoch back after an open, logs no open for a queue that never held (qom-get status). Statics left as three statics, not a struct: they have no reset, so a struct buys nothing. Plant: --plant same-epoch-switch sets x-plant-same-epoch (old switch); reprotect-same-epoch gives gate oracle INVALID block 17: blocks go up by one (red), reprotect-cycles PASS (green). Also ok seed 1: poc-c-late-hold, reprotect-receiver-killed, reprotect-witness-return, failover-cycles, rejoin-delta-failover. just e2e exit 0, 227 s, load 13-18; release-check OK (fingerprints extended). eval fused-txn/kv x3, master vs branch on the same QEMU binary: pause/hold p50 ranges overlap. hyp H-31e66f6c supported. Part 4 (session id in cut replies and hello): closed by decision, part 2 left no gap for it to close. Not pushed (owner rule): fork bennu 7d1ec8c and master 25fbdef are local only; the flake fetches the gitlink from origin, so a clean checkout cannot build until the fork commit is pushed.
<!-- SECTION:NOTES:END -->
