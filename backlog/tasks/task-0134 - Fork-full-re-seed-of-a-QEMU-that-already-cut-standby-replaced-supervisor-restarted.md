---
id: TASK-0134
title: >-
  Fork: full re-seed of a QEMU that already cut (standby replaced, supervisor
  restarted)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:17:30Z'
updated_date: '2026-12-15T05:36:32Z'
labels:
  - mvp
  - fable-review
dependencies: []
priority: high
ordinal: 132000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-14 (code read of migration/bennu.c at fork c27ba91954b and gate_io.rs; not run). QEMU keeps session state across supervisors: bennu_tracking, bennu_blocks_shipped, the dirty bitmap, bennu_last_cut, and filter-bennu's epoch counter. A second supervisor on the same QEMU cannot protect it: x-bennu-seed-pass refuses once the first cut was taken; its first x-bennu-cut (parent 0, blocks, skip-zero) would carry only the pages dirty since the previous cut, not all of RAM; and Gate::closed_by_cut then stops it on the epoch mismatch (queue epoch N against the supervisor's 1). That last check is the only thing between a replaced standby (fresh RAM file, receiver at generation 0) and a partial RAM image committed as generation 1. Unreachable on the rig today (every run starts a fresh primary QEMU; rejoin seeds from a promoted QEMU that never cut), but standby replacement, a supervisor restart and every re-protection after the first need it. Fix: a way to start a new session on a running QEMU (e.g. x-bennu-seed-pass 'restart': mark the whole shared block dirty, clear blocks-shipped, last-cut and the pre-ship countdown), and a supervisor that starts at parent 0 uses it and adopts the queue's filling epoch (x-bennu-queue) instead of assuming 1.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Journey: primary protected for some cuts; standby QEMU, receiver and RAM file replaced by fresh ones; a new supervisor live-seeds; RAM oracle equal at the first cut and a failover after it passes the checker
- [x] #2 Planted (the restart left out) on the same journey: the oracle names pages missing on the standby, red then green
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
x-bennu-restart in the fork (new session: forget blocks-shipped, last cut, pre-ship countdown; mark every shared page dirty). Supervisor calls it at every session start except a delta rejoin (--seed-base); Gate adopts the queue's filling epoch at attach. Journeys poc-c-reseed-oracle (equal) and plants poc-c-reseed-no-restart / poc-c-reseed-skip-pass.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed (merge 223b43f; fork b684da4c223): QMP x-bennu-restart forgets the old session (blocks shipped, last cut, pre-ship countdown) and marks every shared page dirty; every supervisor cut session starts with it except a delta rejoin (--seed-base keeps its tracked set). Gate::attach adopts the queue's filling epoch (x-bennu-queue); the new session's first batch is that epoch with parent 0, which a fresh receiver takes. Journeys (just reprotect, 3 runs each): poc-c-reseed-oracle equal x3 (restart 191-218 us, pass 1 sees all 32768 pages), poc-c-reseed-skip-pass names-skipped-pass x3 (99-145 pages), poc-c-reseed-no-restart (plant, AC2) names-unseeded-pages x3 (4511-4822 pages, all zero on the new standby). Clean + no-restart run in e2e (~7 s each). Gate: e2e run 1 FAIL partition-old-primary-returns (H-f99f0c4f, the known late-ack flake: ack 17 retransmitted after the heal), run 2 INVALID fence-grant-before-fence ack-before-reply-frame (new H-3b595a75: client not held across the planted late fence), run 3 exit 0 (413 s). AC1's 'failover after it' is shown by TASK-0138's reprotect-cycles (the re-seeded standby promoted by its detector, checker PASS). Gotchas: no-restart cannot use --live-seed (QEMU refuses seed-pass once blocks shipped); loading the device state on the planted standby can kill QEMU (virtio rings from zero pages), so that plant skips the ROM check; the first session's supervisor.log/queue.log are moved aside (create_new).

AC1's failover after a re-seed: reprotect-cycles (merge e75c6d5) promotes the third re-seeded standby by detector + witness, checker PASS, in e2e.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
x-bennu-restart in the fork; every supervisor session restarts (except a first-session delta rejoin); gate adopts the queue epoch; reseed oracles equal / plants caught 3 of 3.
<!-- SECTION:FINAL_SUMMARY:END -->
