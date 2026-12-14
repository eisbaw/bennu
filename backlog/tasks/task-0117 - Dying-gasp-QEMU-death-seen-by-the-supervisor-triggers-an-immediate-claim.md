---
id: TASK-0117
title: 'Dying gasp: QEMU death seen by the supervisor triggers an immediate claim'
status: To Do
assignee: []
created_date: '2026-12-14T06:25:36Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 116000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). When QEMU dies but the host lives, the supervisor sees QMP EOF: it sends a term-tagged 'primary dead' notice to the standby (supervisor death: an ExecStopPost-style hook or the kernel's RST on the replication TCP). The standby claims at once, still through witness and fence. Detection for crash-class faults ~47 -> ~1 ms, kill->reply ~30-40 ms. Does nothing for freeze+link-cut, power loss or partition. The notice must be authenticated (TASK-0074) or it becomes a way to force failovers.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 New fault kind: SIGKILL QEMU with links up; kill->reply measured before/after, checker PASS
- [ ] #2 A forged or stale-term notice does not cause promotion (planted, red then green)
<!-- AC:END -->
