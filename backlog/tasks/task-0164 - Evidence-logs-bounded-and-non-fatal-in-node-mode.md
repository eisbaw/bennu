---
id: TASK-0164
title: Evidence logs bounded and non-fatal in node mode
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:25Z'
updated_date: '2026-12-15T22:40:13Z'
labels:
  - availability
dependencies: []
priority: high
ordinal: 161000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. gate.log, supervisor.log, the QMP transcript, queue.log (50 lines/s) and receiver.log grow without bound (est. ~1 GB/day idle from queue.log alone); a full filesystem makes the next gate-log write fail, which ends the supervisor with the gate holding (the standby's receiver exits). One sink per process with a policy: rig mode complete and fatal, node mode bounded (rotation or ring) and non-fatal. Decisions never read logs: node::granted_term and Gate::attach take typed state (witness lease, x-bennu-queue reply).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Node mode: a log write error (full or read-only fs, planted) does not end the supervisor or receiver, shown red then green; log size bounded over a long run; node::granted_term gone
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
evlog.rs: one policy per process (--logs complete|bounded; the node sets bounded by default, config 'logs complete' for the rig's). Bounded: a log past 32 MiB is copied to <name>.1 and emptied in place (O_APPEND handles follow), a failed open/write is reported once per streak on stderr and dropped; status files likewise. Covers supervisor.log, gate.log, the QMP transcripts, queue.log, receiver.log (its per-call reopen sites too), the node log. node::granted_term gone: after a promotion the node reads the witness lease (holder must be this node). Gate: the node no longer writes gate.log; a node supervisor (--node, queue gate, no gate.log yet) creates it (Gate::create_queue, epoch from x-bennu-queue); Gate::attach stays for the rig. Found while testing: a role's stderr was a file on the same file system and eprintln! panics when that write fails; the node now pipes role stderr and copies it to <role>.stderr (bounded sink) and its own stderr. Journey node-log-full (both nodes' dir on an 8 MiB tmpfs, filled at ack 10, kill at 40): PASS 3 of 3, both roles report ENOSPC and serve on, the promoted node's sole supervisor too. Red control node-log-full-complete: client stalls after 11-15 acks, primary node names the full fs, 3 of 3. Size bound: unit test (cap 1000, 300 lines, two handles). Recipe: just log-full. Limits: QEMU's own files (console, qemu.stderr) and the vm-dir are not covered; a line racing a rotation may be lost; the receiver reports once per reopened handle.

Follow-up (d0e0a48): rotation was copy-then-truncate; under the gate the evlog test took 223 s because copy_file_range of a 1 KB file blocked 5-19 s on this host's loaded ZFS, and the supervisor writes gate.log on the cut path. Now rename to <name>.1 and start a new file; every bounded write checks the path still names its handle's file and reopens otherwise (another handle rotated, or an earlier open failed). Test 0.01 s; node-log-full re-run PASS.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Node mode logs are bounded (32 MiB + one rotated copy) and best effort; rig mode stays complete and fatal. granted_term removed (lease), node supervisors create their own gate.log, role stderr piped through the node. node-log-full PASS 3/3, red control 3/3.
<!-- SECTION:FINAL_SUMMARY:END -->
