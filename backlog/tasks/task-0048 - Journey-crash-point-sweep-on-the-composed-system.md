---
id: TASK-0048
title: 'Journey: crash-point sweep on the composed system'
status: To Do
assignee: []
created_date: '2026-12-13T12:34:58Z'
updated_date: '2026-12-13T14:39:56Z'
labels:
  - journey
  - wave-2
dependencies:
  - TASK-0045
  - TASK-0046
  - TASK-0047
  - TASK-0054
ordinal: 48000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Gap 4: a crash-point sweep on the composed system (x-remus-cut, output policy as the default, resident standby, netlink gate). Kill points: mid-cut, mid-transfer, after the standby commits and before it ACKs, after the ACK and before release, and receiver mid-apply then promote (redo). Traps: the checker requires 'kill after-ack K' (otherwise INVALID kill-trigger-mismatch); under the output policy a client holding after ack K leaves the guest quiet, so no cut happens; log-line kill triggers have latency (TASK-0037), so a late kill silently becomes a different point.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Each point is reached by: client holds after ack K; rig arms the point (a test-only hold-at-point hook in supervisor or receiver) and releases the client; the cut holding reply K+1 reaches the point and the kill is sent while held. The rig log records kill after-ack K plus 'note crash-point <name> epoch <E>'. A point not reached within T gives INVALID crash-point-not-reached <name>, never PASS
- [ ] #2 Whole generation: the receiver logs activated <gen>, equal to the generation expected for the point (old for mid-cut and mid-transfer; new for after-commit, after-ACK, and mid-apply after redo); the promoted RAM file equals the reference copy at that cut (oracle names any differing GPA), and device state matches (TASK-0047)
- [ ] #3 Planted promote-without-redo on the receiver mid-apply point gives a named failure (the oracle names a GPA, or 'activated E-1 expected E'), shown red then green
- [ ] #4 In just e2e: the after-commit-before-ACK point and the plant. The sweep (about 3 runs per point) is a measurement outside the gate, linked from hyp
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0045/0046: (1) The supervisor retries a failed x-remus-cut once in the same stopped window (same epoch, one gate block); a crash point 'mid-cut' can use --plant fail-after-clear (fires at the first cut after the seed whose read-only compare shows --victim changed; victim = the guest's remus_marker page, found by remus_wire::marker::find). (2) Under --policy output a quiet guest never cuts: poc.rs tracking() drives cuts with ID queries (query_node_to) until 'done'. (3) The cross-check shadow now models the standby (applied from the sealed batch), so a missed page stays reported at later cuts; outside the fail-after-clear/clear-dirty-bit plants the first miss ends the run. (4) Promotion of a PoC-C standby now also loads the 'blocks' file the receiver kept from the seed (x-remus-load-blocks) before the device state; a sweep that kills before the seed is committed must expect promotion to fail on a missing blocks file, which is right (no promotable generation). (5) Supervisor stdout lines of other kinds are dropped by wait_line; collect with Supervisor::drain if order matters.

forward-carried from TASK-0054: output is now the supervisor default (policy::DEFAULT). A crash point that needs a cut while the client holds after ack K gets none under output (the guest is quiet): either release the client so reply K+1 triggers the cut (as AC1 plans), or pin --policy periodic as poc-a2-kill-mid-ship does. Unpinned, such runs stall until SUPERVISOR_TIMEOUT (30 s) with 'no <word> line'.
forward-carried from TASK-0047: AC2's 'device state matches' is available: run promote_resident/load_and_cont, which re-saves the standby before cont, then promoted_dev_check(out, scenario, keep_dir/<epoch>.dev, p.resave, false); pass keep_dev in SupArgs (supervisor --keep-dev). For a point whose expected generation is the OLD one, compare against keep_dir/<old epoch>.dev: the supervisor keeps every epoch. The re-save needs the fork's kvmclock fix (qemu 138392c49c) or kvmclock/clock differs and the promoted clock moves. Re-save costs about 6 ms before cont (split-dev-resave-ms).
<!-- SECTION:NOTES:END -->
