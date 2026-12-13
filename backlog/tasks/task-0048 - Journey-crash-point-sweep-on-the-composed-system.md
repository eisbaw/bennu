---
id: TASK-0048
title: 'Journey: crash-point sweep on the composed system'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:34:58Z'
updated_date: '2026-12-13T15:31:52Z'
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
- [x] #1 Each point is reached by: client holds after ack K; rig arms the point (a test-only hold-at-point hook in supervisor or receiver) and releases the client; the cut holding reply K+1 reaches the point and the kill is sent while held. The rig log records kill after-ack K plus 'note crash-point <name> epoch <E>'. A point not reached within T gives INVALID crash-point-not-reached <name>, never PASS
- [x] #2 Whole generation: the receiver logs activated <gen>, equal to the generation expected for the point (old for mid-cut and mid-transfer; new for after-commit, after-ACK, and mid-apply after redo); the promoted RAM file equals the reference copy at that cut (oracle names any differing GPA), and device state matches (TASK-0047)
- [x] #3 Planted promote-without-redo on the receiver mid-apply point gives a named failure (the oracle names a GPA, or 'activated E-1 expected E'), shown red then green
- [x] #4 In just e2e: the after-commit-before-ACK point and the plant. The sweep (about 3 runs per point) is a measurement outside the gate, linked from hyp
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Hold-at-point hooks in supervisor/receiver (test-only env/flag), rig arms point after client holds after ack K, release client, wait 'held' line, kill; note crash-point; checker: crash-point-not-reached, activated gen + RAM oracle + dev compare; plant promote-without-redo; e2e gets after-commit point + plant; sweep outside gate linked from hyp
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0045/0046: (1) The supervisor retries a failed x-remus-cut once in the same stopped window (same epoch, one gate block); a crash point 'mid-cut' can use --plant fail-after-clear (fires at the first cut after the seed whose read-only compare shows --victim changed; victim = the guest's remus_marker page, found by remus_wire::marker::find). (2) Under --policy output a quiet guest never cuts: poc.rs tracking() drives cuts with ID queries (query_node_to) until 'done'. (3) The cross-check shadow now models the standby (applied from the sealed batch), so a missed page stays reported at later cuts; outside the fail-after-clear/clear-dirty-bit plants the first miss ends the run. (4) Promotion of a PoC-C standby now also loads the 'blocks' file the receiver kept from the seed (x-remus-load-blocks) before the device state; a sweep that kills before the seed is committed must expect promotion to fail on a missing blocks file, which is right (no promotable generation). (5) Supervisor stdout lines of other kinds are dropped by wait_line; collect with Supervisor::drain if order matters.

forward-carried from TASK-0054: output is now the supervisor default (policy::DEFAULT). A crash point that needs a cut while the client holds after ack K gets none under output (the guest is quiet): either release the client so reply K+1 triggers the cut (as AC1 plans), or pin --policy periodic as poc-a2-kill-mid-ship does. Unpinned, such runs stall until SUPERVISOR_TIMEOUT (30 s) with 'no <word> line'.
forward-carried from TASK-0047: AC2's 'device state matches' is available: run promote_resident/load_and_cont, which re-saves the standby before cont, then promoted_dev_check(out, scenario, keep_dir/<epoch>.dev, p.resave, false); pass keep_dev in SupArgs (supervisor --keep-dev). For a point whose expected generation is the OLD one, compare against keep_dir/<old epoch>.dev: the supervisor keeps every epoch. The re-save needs the fork's kvmclock fix (qemu 138392c49c) or kvmclock/clock differs and the promoted clock moves. Re-save costs about 6 ms before cont (split-dev-resave-ms).

Implemented (commits 887955f acceptance, a268898 code, merge 5f4c986 --no-ff).
How each point is reached: client holds after ack K (HoldAt::KillAck); rig arms the hook ('crash-point' on stdin of supervisor or receiver, confirmed by 'armed'); rig releases the client; reply K+1 waits in the gate and the output policy cuts (no periodic pin needed for any point: releasing the client is what produces the cut, per the TASK-0054 note); the cut parks at the point ('held <point> epoch <E> parent <P>'); rig notes 'crash-point <point> epoch <E>' and kills after-ack K. Not held within 10 s: the rig kills anyway and the checker says INVALID crash-point-not-reached (manifest 'crash-point <name>' + rule in FORMATS.md).
Retry semantics / fault knob (TASK-0045/0046 note): mid-cut fires after the final x-remus-cut attempt returned, i.e. after any retry; a kill between a failed attempt and its retry is not swept (same expected generation, nothing left the primary) -> TASK-0060. fail-after-clear was not composed in.
Blocks file (TASK-0045 note): every point is after the seed was committed, so promotion always finds 'blocks'; no pre-seed point was swept.
Device state (TASK-0047 note): compared against keep_dir/<expected>.dev (old points: the parent epoch), with the re-save before cont.
Whole generation: receiver.log 'activated <E>' (written at promotion by receiver::activate); RAM file copied right after redo and before the device load (kvmclock page) and compared with the supervisor's --keep-ram copy of that cut (plain copy while stopped, newest two kept; old one deleted first or the 512 MiB tmpfs fills: hit once, 'No space left on device').
Gotchas: (1) the checker alone does not catch a wrong generation: mutant 'redo picks the older committed batch' at mid-apply gave checker PASS but 'expected 16 activated 15 outcome wrong-generation'. (2) The plant ends at the RAM oracle: a torn guest has no deterministic checker verdict. (3) The RAM snapshot costs ~95-150 ms in split-ram-snapshot-ms and --keep-ram ~a 128 MiB copy per cut: crash-* failover/hold numbers are not latency data.
Gate: nix develop -c just e2e on the pending merge: exit 0, selftest passed (40 checks), rig part 16:17:23-16:23:04 (~5.7 min of 10), whole recipe 9m18s. Sweep: just crash-sweep 3 1 exit 0, 21 runs, 0 not as expected (target/crash-sweep/20261213T162434-3437864/report), hyp H-80667c5a supported (E-decb3193).

Limitation on AC1: the hook fires at the first cut after arming; the rig does not prove that cut carries reply K+1 (the guest is quiet after ack K, so in practice it is; all 18 reached runs held epoch K+1's cut by epoch arithmetic, not by a frame check).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Crash-point sweep on the composed PoC-C system. Test-only hold hooks (--crash-point) in supervisor (mid-cut, mid-transfer, after-ack) and receiver (after-commit, mid-apply); crash-* journeys kill after-ack K while the point is held, note 'crash-point <name> epoch <E>', and judge activated generation (receiver.log), RAM vs --keep-ram copy of that cut, device state vs --keep-dev. Checker: INVALID crash-point-not-reached. Plant promote-without-redo ends torn at the RAM oracle. e2e: crash-after-commit + plant (exit 0, 40 checks). Sweep: 3 runs per point, all whole and PASS; plant torn 3/3; unreached INVALID 3/3; hyp H-80667c5a supported. Parked: TASK-0060.
<!-- SECTION:FINAL_SUMMARY:END -->
