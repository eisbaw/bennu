---
id: TASK-0054
title: Output policy becomes the supervisor default
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:39:26Z'
updated_date: '2026-12-13T14:12:45Z'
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
- [x] #1 Existing journeys keep their verdicts and their plant evidence (planted-clear, dropped-page, stalled-epoch, armed); policy-dependent scenarios pin their policy; the journey.expected and gate.expected comments are updated in an acceptance/-only commit
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
One source for the default (policy::DEFAULT = output) used by remus-rig supervise and the rig. Journeys that need cuts without client output pin periodic: oracle() runs (--epochs, drop-page / clear-dirty-bit / drop-rom-byte) and poc-a2-kill-mid-ship (cuts while the client holds). Tracking runs and measure/poc-d already pin theirs. Every other journey (poc, poc-a2, poc-c, early-release and ack-before-publication plants, reboot) runs the default. Branch task-0054-output-default: acceptance-only commit (journey/gate/oracle.expected comments), then code, merge --no-ff after just e2e.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0045/0046: poc-c-fail-after-clear and poc-c-migrate-refused already pin --policy output (cuts driven by ID queries, --epochs 10); every other oracle scenario passes no --policy, so it runs periodic today and would change under a new default: pin periodic explicitly in SupArgs (oracle(), measure() already pins its own). The plant fail-after-clear needs cuts after the victim write; under output that holds only while the rig keeps producing output (the query loop), and wait_line drops non-matching lines.

Landed f59585b (merge of 863e103 acceptance-only, f576b4c code). policy::DEFAULT = output is the one place the default lives. Journeys without --policy (poc, poc-early-release, poc-a2, poc-a2-early-release, poc-c, -early-release, -ack-before-publication, -unchecked, -reboot) now cut on output: supervisor.log shows 1 seed + 14 output triggers each; plant evidence unchanged (lost ID 12 named in each early-release / ack-before-publication run; drop/clear plants name their page). Pinned periodic: poc-a2-kill-mid-ship and the oracle() runs (oracle, drop-page, clear-dirty-bit, drop-rom-byte). Red evidence for the pins: unpinned, poc-a2-kill-mid-ship fails 'no stalled line' and poc-c-oracle 'no done line' after 30 s (guest quiet, no cut). Gate on the merge: just e2e exit 0, selftest 37 checks, 192 cargo tests.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Output (PRD decision 8) is the supervisor default via policy::DEFAULT; journeys keep verdicts and plant evidence; quiet-guest runs pin periodic with red evidence that they must. Merge f59585b, just e2e green.
<!-- SECTION:FINAL_SUMMARY:END -->
