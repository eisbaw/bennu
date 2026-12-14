---
id: TASK-0112
title: >-
  Promotion prepared at suspicion; fence and grant in parallel with redo and
  device load
status: To Do
assignee: []
created_date: '2026-12-14T06:25:28Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 111000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). Detection is ~47 of ~83 ms and the documented promote sequence reads serial (detect, claim, fence, grant, redo, device load, cont, re-emit). Only cont and emission need the grant: start redo and device load at detection concurrent with the claim; step 2, start them at a 'suspect' threshold (2 missed beats, 20 ms). Expected kill->reply 77-91 -> ~60-70 ms with no change in false promotions. Risk: a false suspicion leaves device state loaded while batches keep arriving; either a second device load must work or only the idempotent redo is speculative.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Falsifier first: stamp claim, grant, redo-done, load-done, cont in a pocj-isolate run; if cont already follows the grant within ~2 ms, record that and stop
- [ ] #2 Otherwise: kill->reply measured before/after (~3 runs), checker PASS; a false suspicion that is then refused leaves the standby able to apply and promote later (oracle match)
<!-- AC:END -->
