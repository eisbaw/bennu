---
id: TASK-0143
title: 'Lineage on the link: the receiver and the supervisor compare terms at connect'
status: To Do
assignee: []
created_date: '2026-12-14T22:19:45Z'
labels:
  - mvp
dependencies: []
priority: medium
ordinal: 141000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD invariant 6 says checkpoints carry a leadership term and a former primary can never overwrite the promoted lineage. The batch header has epoch and parent only; the term lives in the witness and in the detector's claim. A receiver started for a rejoin begins at generation 0 with no notion of whose stream it accepts (TASK-0116 known gaps). Today a fenced old primary cannot reach it only because its supervisor exited and its links are cut. Add one hello line per connection: the supervisor states the term it serves under and the receiver the term it knows; a supervisor with an older term than the receiver's is refused (it lost the lease), a receiver with a newer term than the supervisor's makes the supervisor stop and hold. The seed and the first batch are accepted only after it.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Planted on the rejoin journey: the old primary's supervisor (term T) reconnects to the rejoined standby's receiver (term T+1) after the heal: refused naming both terms, nothing written to the RAM file; red (accepted) then green
- [ ] #2 Unit: hello parse and the two refusals
<!-- AC:END -->
