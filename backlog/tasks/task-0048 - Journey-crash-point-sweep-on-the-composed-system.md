---
id: TASK-0048
title: 'Journey: crash-point sweep on the composed system'
status: To Do
assignee: []
created_date: '2026-12-13T12:34:58Z'
updated_date: '2026-12-13T12:39:27Z'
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
