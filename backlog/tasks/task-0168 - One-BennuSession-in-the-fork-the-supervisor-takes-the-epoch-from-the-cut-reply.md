---
id: TASK-0168
title: >-
  One BennuSession in the fork; the supervisor takes the epoch from the cut
  reply
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:33Z'
updated_date: '2026-12-16T06:44:18Z'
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
- [ ] #1 Re-seed, rejoin and failover-cycles journeys PASS with the supervisor holding no epoch counter of its own; fork has one session struct
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0139/0162: x-bennu-cut and x-bennu-release now take boxed QAPI argument structs (BennuCutArgs, BennuReleaseArgs) so their plant members can be conditional on CONFIG_BENNU_PLANTS; a session id echoed in cut replies goes into BennuCut (a plain member). The rig's plant journeys need the dev build (--enable-bennu-plants).

Scoping stop (orchestrator steer: keep it small, stop if it grows); nothing changed in code. Surface measured by reading: (a) fork migration/bennu.c: session state is bennu_blocks_shipped, bennu_last_cut, bennu_countdown(+_pages), reset by qmp_x_bennu_restart; bennu_tracking/bennu_blocker/bennu_cut_fd are process state and stay static. (b) net/filter-bennu.c: bennu_epoch, bennu_released, bennu_evented are globals; filter_bennu_status_changed lowers bennu_released to bennu_epoch-1 on re-hold, which the AC's 'released watermark only rises / mode switch is an epoch boundary' changes: an output-commit semantics change (gate oracle, FORMATS 'Unprotected frames', poc-c-late-hold) that needs its own plant. (c) QAPI: a session id member in BennuCut (qapi/migration.json, the boxed args per the TASK-0139 note) and in the replication hello (delta.rs). (d) supervisor: gate::Plug's epoch counting is shared with the sch_plug drivers (Tc/Netlink, which do need it); queue mode would stop counting: Plug::starting_at, Gate::closed_by_cut/queue_state's equality checks, Fork::new_session's field list; ~16 Plug call sites outside gate.rs. Fork change => qemu-bennu push + gitlink + full e2e. Proposed split, each its own merge: (1) fork-only: one BennuSession struct in bennu.c reset by x-bennu-restart, no interface change (pure tidy, oracle journeys unchanged); (2) queue-mode supervisor takes the epoch from x-bennu-cut's queue-epoch and keeps no counter (Plug only for sch_plug), refusing more unacked cuts than --inflight; (3) gate mode switch as an epoch boundary (released only rises) with a plant showing the old lowering would be caught; (4) session id echoed in cut replies and the hello, only if (2) leaves a gap that it closes.

Part 1 (fork-only, qemu 3d8dbed): blocks_shipped, last_cut, countdown(+_pages) are one BennuSession in migration/bennu.c, reset in one place (bennu_session_reset, called by x-bennu-restart); tracking, blocker and cut file stay process state; no interface change. Bite of the single reset point: mutant reset-does-nothing -> poc-c-reseed-oracle red (x-bennu-seed-pass refused, 'first cut was taken'); clean green. filter-bennu.c's statics are part 3's (output-commit semantics).

Part 1 gate: just e2e exit 0, 249 s, load 2.8-3.9; release-check OK. Part 2 not started (stopped: it grows): besides Plug/closed_by_cut/queue_state, the supervisor reads gate.filling() at about ten hot-path sites (epoch naming before a cut, held-event comparison in the output trigger, self-check, planted-late-hold, the record of each cut); without a supervisor counter each must take the epoch from QEMU (x-bennu-queue or the last cut reply + 1). grep 'gate.filling()' crates/bennu-rig/src/supervisor.rs. Plan it as its own task with the held-event comparison first.
<!-- SECTION:NOTES:END -->
