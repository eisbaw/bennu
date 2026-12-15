---
id: TASK-0147
title: 'Re-protection at real size: seed MB/s and the standby QEMU start'
status: To Do
assignee: []
created_date: '2026-12-14T22:19:53Z'
updated_date: '2026-12-15T05:21:22Z'
labels:
  - perf
  - fable-review
dependencies: []
priority: low
ordinal: 145000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0116/0127 numbers are for a guest that wrote about 160 MB: seed 0.7-1.0 s (about 200 MB/s on veth), standby QEMU start 1.2-1.5 s at 8 GiB against 0.7 s at 128 MiB. Time unprotected after a failover is these two. Unmeasured: a guest that wrote most of its RAM. The seed path is single-threaded and passes over each page several times (zero test, copy into the message, CRC, send; on the standby CRC and one pwrite per page), and pass 1's index is built under the BQL (65-161 ms for 2M pages; it scales with RAM). Why the QEMU start grows with RAM is not known (a guess: memslot or backend setup). The eval note's idea stands: start the new standby QEMU before killing the stopped old one. Only matters once re-protection runs on its own (the re-protection task); do the cheap parts.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 rejoin-full with a guest that wrote 6 of 8 GiB: seed MB/s, pass-1 BQL time and QEMU start, 3 runs; the slowest stage named
- [ ] #2 One change on that stage with before and after
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2 (2026-12-15): stays low. The convergence of the seed on a slow link is TASK-0155 (a correctness-of-pause matter, medium); this task keeps raw seed speed and the standby QEMU start.

forward-carried from TASK-0138: at 128 MiB, stopped seed cut, kill -> re-protected 2.14-2.20 s = --unprotected-after (1.0 s + claim) + standby node start 0.58-0.75 s (QEMU + receiver incl. the lease query) + the supervisor's retry phase (0-1 s, --reprotect-ms) + seed and first cut ~0.1 s (22.7 MB). x-bennu-restart 0.2-0.35 ms. Re-protection uses --live-seed if the supervisor has it (not measured here).
<!-- SECTION:NOTES:END -->
