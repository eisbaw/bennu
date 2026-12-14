---
id: TASK-0119
title: >-
  Journal-covered ACKs: release pure TCP ACKs on journal confirmation, no cut
  (speculative)
status: To Do
assignee: []
created_date: '2026-12-14T06:25:39Z'
updated_date: '2026-12-14T22:21:00Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
priority: low
ordinal: 118000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). With the packet journal, inbound client frames are held on the standby; a pure TCP ACK only acknowledges input, so it might be released once the journal confirms the frame, without a cut. Helps inbound-heavy flows (uploads), where every ACK now forces a cut and a 9-14 ms hold. High risk: weakens invariant 1 to 'covered by checkpoint or journal'; the promoted guest's TCP timestamps restart from the checkpoint behind already-released ACKs, so the client may discard segments up to the background interval; the journal link becomes correctness-critical (TASK-0097). Owner decision before any build.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Falsifier first: count pure ACKs among held frames in an upload workload; if near zero on the eval workloads, park
- [ ] #2 Only with owner OK: design note on the invariant change before code
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner context 2026-12-14: guests will likely run WireGuard, so the host sees only encrypted UDP and cannot tell a pure TCP ACK from data. Journal-covered ACKs cannot work for that deployment; parked.
<!-- SECTION:NOTES:END -->
