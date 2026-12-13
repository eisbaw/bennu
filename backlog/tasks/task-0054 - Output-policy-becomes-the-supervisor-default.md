---
id: TASK-0054
title: Output policy becomes the supervisor default
status: To Do
assignee: []
created_date: '2026-12-13T12:39:26Z'
updated_date: '2026-12-13T13:47:44Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 54000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD Decision 8. This changes expected verdicts, so it follows Decision 11: an acceptance/-only commit, then the code, then a --no-ff merge. Plants that need N cuts or exact triggers (clear-dirty-bit, drop-page with --epochs, early-release) can quietly stall or hit a trigger mismatch under the output policy, so scenarios that depend on a policy pin it explicitly.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Existing journeys keep their verdicts and their plant evidence (planted-clear, dropped-page, stalled-epoch, armed); policy-dependent scenarios pin their policy; the journey.expected and gate.expected comments are updated in an acceptance/-only commit
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0045/0046: poc-c-fail-after-clear and poc-c-migrate-refused already pin --policy output (cuts driven by ID queries, --epochs 10); every other oracle scenario passes no --policy, so it runs periodic today and would change under a new default: pin periodic explicitly in SupArgs (oracle(), measure() already pins its own). The plant fail-after-clear needs cuts after the victim write; under output that holds only while the rig keeps producing output (the query loop), and wait_line drops non-matching lines.
<!-- SECTION:NOTES:END -->
