---
id: TASK-0094
title: Witness lease on stable storage; measure its sync cost
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T23:53:06Z'
updated_date: '2026-12-16T04:22:42Z'
labels:
  - hardening
  - wave-4
  - parked
  - mvp
dependencies: []
priority: high
ordinal: 93000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0066. The rig keeps the witness's lease on a tmpfs: it survives a witness process restart (shown in fence-partition), not a host power loss. On the dev host's ZFS the stage+fsync+rename+dir-fsync pair added ~200 ms between fence and grant. A real witness must sync to stable storage; measure that cost on the lab witness (TASK-0012) and keep it out of the takeover budget or bound it.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Witness killed (-9) and restarted with its state on a real file system: a second claim of the granted term is refused; fence -> grant time with the fsync measured, 10 claims
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium: a real witness restarts. Lean: the rig's ~200 ms was ZFS on the dev host; measure on the witness box's file system.

COMPASS review 2026-12-16 (549de2d). Underrated: on the dev host's ZFS the lease fsync added about 200 ms between fence and grant; a hidden failover cliff once the witness leaves tmpfs. Measure now on a real fs.

Built in a6fd434. Measured first on the dev host's ZFS (where the ~200 ms came from): the old write is two syncs (fsync of the staged file + fsync of the directory after the rename). Bare writes, 10 each: load ~110: old 41-145 ms (median ~54), in-place pwrite+fdatasync 19-29 ms (median ~23); load ~30: 2.4-3.5 vs 1.1-1.5 ms. Cost = ZIL commits, so the fix is one sync per grant: a two-slot state file (256-byte slots, lease text + CRC32C, term T in slot T mod 2), written in place + sync_data; created once whole (stage, sync, rename, dir sync). Torn write -> CRC fails -> the lease before it. Grant still answered only after the sync. Through answer() (witness_store_cost, ignored test, 10 grants, local confirming agent, ZFS, load ~9), fenced->granted median 1.3-1.6 ms (3 runs), old store 2.6-3.3 ms (3 runs). fence-partition now keeps the witness state on the run dir's ZFS (not tmpfs), kill -9s and restarts the witness: second term 2 for the old holder refused; fenced->granted 3.3 ms in the gate run (11.8 ms standalone). Bites: a_torn_slot_reads_as_the_lease_before_it (red with one slot for all terms), store_writes_its_slot_in_place (red with the old stage+rename store and with one slot). Rejected: overlapping the store with the fence (persisting T+1 before the fence confirms lets a restarted witness regrant T+1 without the fence: unsafe). Limits: a power-loss test is not possible on the rig (page cache survives kill -9); the lab witness's own disk is TASK-0012. The other witness journeys keep tmpfs state (timed journeys, no extra sync jitter under load). Gate: e2e exit 0, wall 223 s, load 6.1->5.3.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Witness lease: one in-place slot write + data sync per grant (two-slot CRC file); fence->granted halved on ZFS (1.3-1.6 vs 2.6-3.3 ms at load ~9; 19-29 vs 41-145 ms bare at load ~110); torn-write and in-place tests bite; fence-partition restarts the witness with state on ZFS.
<!-- SECTION:FINAL_SUMMARY:END -->
