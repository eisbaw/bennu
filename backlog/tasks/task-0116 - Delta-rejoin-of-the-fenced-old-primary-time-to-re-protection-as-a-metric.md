---
id: TASK-0116
title: Delta rejoin of the fenced old primary; time to re-protection as a metric
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T06:25:34Z'
updated_date: '2026-12-14T21:31:06Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 115000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). After a failover the fenced old primary differs from the promoted lineage only in pages it dirtied since the last acked epoch plus pages the new primary dirtied since promotion. Stop the old QEMU, keep its RAM file, overwrite that union from the new primary, start a fresh standby on it. Expected well under 1 s unprotected (QEMU start dominates) vs a full seed today; makes a false detection cheap, which permits a shorter timeout. Risk: the dirty set is read from a fenced, possibly hung QEMU; a crashed host lost it and needs a full seed; non-shared blocks (TASK-0056) and lineage checks add work.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Falsifier first: after a pocj-isolate run, diff the old primary's RAM file against the promoted generation; the differing pages must be a subset of the old dirty bitmap plus the in-flight batch, else record unsound and stop
- [x] #2 Otherwise: time to re-protection measured vs a full seed; the rejoined standby passes the full-state oracle and a second failover
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Falsifier: fork keeps the last cut's page set and x-bennu-dirty (stopped VM: dirty since the last cut plus what it carried); the promoted standby keeps a copy of generation G; after pocj-isolate, diff(old RAM, G) must be a subset. Stop if not. 2. Rejoin: track dirty pages on the promoted QEMU from promotion (before the load); stop and kill the old QEMU, keep its RAM file; start a fresh standby on it plus a receiver; the new primary's supervisor live-seeds with pass 1 = (its dirty since promotion) + (old dirty set), no zero skipping; then the normal first cut. Measure time to re-protection against a full live seed into a fresh file. 3. Rejoined standby: RAM oracle at the first cut; second failover (rig-driven, own recipe if long).
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Falsifier (AC 1) holds: rejoin-falsify (pocj-isolate, then stop the old QEMU, x-bennu-dirty, diff its RAM file against the generation the standby promoted, kept by --keep-generation), seeds 1..3: 49 pages differ, all in the 56 named (dirty since the last cut 33, plus the last cut, which the standby never committed); outside 0. Control: the dirty bitmap alone leaves 22 of the 49 outside, so the in-flight batch is needed and the check can fail. Earlier runs on the first build: 49, 49, 90 differing, outside 0.

Rejoin built (rejoin.rs; rejoin-delta in e2e, just rejoin for full + second failover). 8 GiB re-protection delta 1.37-1.65 s vs full live seed 1.99-2.31 s; standby QEMU start is 1.2-1.5 s of it (128 MiB: no difference, QEMU start dominates). Oracle equal at the first cut (delta and full, 128 MiB x3); second failover 3/3 (client done, 0 missing, next reply 215-219 ms). Gotchas: the old primary's set added 0 pages in every run (deterministic guest: the new primary rewrites a superset), so a planted delta without it did not bite and was dropped; the falsifier shows the set is complete. Gaps: inflight 1 only; refused after preship; no lineage/term check on the rejoined receiver; second failover is the rig's promotion, judged on client log + query, not the checker. Follow-up idea (not filed): start the new standby QEMU before killing the stopped old one to take ~1 s off.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Falsifier held (old RAM vs promoted generation within x-bennu-dirty's set, 18 runs; bitmap-only control misses 17-59 pages). Delta rejoin: old RAM file kept, new primary tracks from promotion, live seed of the union. 8 GiB re-protection 1.37-1.65 s vs 1.99-2.31 s full live seed (QEMU start 1.2-1.5 s of it); RAM oracle equal at the first cut; second failover 3/3, no acked ID missing. rejoin-delta in e2e; just rejoin for full + second failover. Gate: just e2e exit 0, 65 checks (one earlier run hit the known poc-c-dev-delta-base flake H-0a374009).
<!-- SECTION:FINAL_SUMMARY:END -->
