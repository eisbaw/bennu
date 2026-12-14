---
id: TASK-0112
title: >-
  Promotion prepared at suspicion; fence and grant in parallel with redo and
  device load
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T06:25:28Z'
updated_date: '2026-12-14T13:43:08Z'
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
- [x] #1 Falsifier first: stamp claim, grant, redo-done, load-done, cont in a pocj-isolate run; if cont already follows the grant within ~2 ms, record that and stop
- [x] #2 Otherwise: kill->reply measured before/after (~3 runs), checker PASS; a false suspicion that is then refused leaves the standby able to apply and promote later (oracle match)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Falsifier: existing TASK-0096 pocj runs give grant->cont 9-22 ms (redo 1-4, ROM blocks 2-5, device load 6-14), so B continues; restamp fresh pocj-isolate runs for the record. Then split promote::resident into prepare (redo, blocks, device load, resave) and finish (cont, mark, announce); the detector runs prepare on a thread from stop_acks, concurrent with the claim, and gates cont and re-emit on the grant. Prep starts only after the probe confirmed and acks stopped: migrate-incoming works once per process and a redo racing the apply could tear RAM, so a refused claim touches nothing. Journey: a supervisor stall of ~100 ms (refused claims) then the PoC-J isolate; checker PASS and promoted epoch newer than the refusal. Measure kill->next reply before/after, ~3 runs per cell.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Falsifier (AC1): on master 64b7164 grant->cont was 10.5-37.6 ms in 6 pocj runs (redo 1-4, blocks 2-5, device load 6-30) from existing receiver.log stamps (granted; self-promoted split-redo-ms, split-blocks-ms, loaded-t, cont-t): well above ~2 ms, so continued.
Built: promote::resident = prepare_resident (redo, blocks, device load, resave) + cont (cont, mark, announce). The detector, after stop_acks, runs prepare_resident on a scoped thread (QMP moved in and back) while claim_until_granted runs; cont and the re-emit only after the grant. Prep starts only after the probe confirmed and acks stopped (migrate-incoming once per QEMU process; a redo racing the apply could tear RAM), so a refused claim touches nothing. Rejected: speculative prep at the timeout/suspicion (step 2 of the idea) for that reason; ROM blocks alone could be speculative (idempotent) but save 2-5 ms at most.
Measured (eval/comparison.md, 3 seeds x pocj-kv, pocj-kv-1g-xlz4, interleaved, load 52-81 from other jobs): grant->cont median 10.8 -> 8.9 and 13.0 -> 5.4 ms; the saving is bounded by the claim (5.5-7.6 ms). Fault -> next reply within noise (detection varies 34-62 ms). kill->reply from the late fence stamp (TASK-0073): relative only.
pocj-refused-isolate (just freeze): 100 ms supervisor stall on ack ceil(K/2) -> 1-2 claims refused on an answered probe, a batch committed after, promoted that batch; PASS 4/4 (checker + gate oracle; no full-state compare on the shipping path).
Limit: a claim the witness never grants leaves the standby loaded and paused (it cannot promote another generation, but acks stopped for good already).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Promotion prep (redo, ROM blocks, device load) runs while the claim is out, from stop_acks; only cont and re-emit wait for the grant. Falsifier: grant->cont was 10.5-37.6 ms before. After: grant->cont median 10.8->8.9 / 13.0->5.4 ms (bounded by the claim's 5-8 ms); end to end within noise. pocj-refused-isolate: refused claims then a real failover, PASS 4/4, promoted the newest batch committed after the refusal.
<!-- SECTION:FINAL_SUMMARY:END -->
