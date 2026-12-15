---
id: TASK-0154
title: 'Kept runs declare whether protection survived: expect protected yes|no'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T23:27:24Z'
updated_date: '2026-12-15T04:14:57Z'
labels:
  - mvp
  - wave-5
dependencies:
  - TASK-0136
priority: high
ordinal: 151000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-15 (code read of bennu-harness check.rs reference() and rules(), FORMATS.md 'kept run'). A kept run passes on: nobody promoted, emitters as declared, the client done, the serving primary holds its own acknowledged IDs. Nothing says the standby still holds a current generation at the end. Today that is implied (without acks the primary holds and the client times out). Once TASK-0136 lands with --unprotected-after 1000 on by default, a weather or partition case declared 'ride-out' passes just the same when the primary dropped protection on the way: weather-flap has hold p99 0.7-1.3 s and weather-rate-10m 0.43-0.64 s, at or near the threshold. The weather matrix would then stop telling ride-out from silently unprotected. Acceptance change first (own commit): a manifest line 'expect protected yes|no' judged from evidence the rig takes, not from a node's own report where avoidable (candidates: the standby's last applied epoch against the primary's last cut after the client ended; the witness's term and sole-holder record). FAIL outcome-mismatch 'protected expected yes observed no'.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Fixture pair: a kept run that ends unprotected with 'expect protected yes' is FAIL outcome-mismatch, with 'no' PASS; every weather-* and partition-* case declares the field
- [x] #2 After TASK-0136 and TASK-0150: outage-50/80/200 redeclared ride-out protected yes, outage-2000 and fence-standby-killed serving primary protected no; 3 runs each as declared, or the mismatches filed
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Manifest 'expect protected yes|no' (optional with the other expect lines); rig log 'lease <term> <holder>' read from the witness's state file after the witness starts and after the client ends; checker: protected = same term in first and last lease line, mismatch FAIL outcome-mismatch, declaration without two lease lines INVALID no-capture-evidence. Fixtures: declared yes/no on a run that went sole, and no lease lines. Rig: every fence/partition/weather journey declares it (failover or sole: no).
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Evidence: manifest 'expect protected yes|no' + rig log 'lease <term> <holder>' (witness state file, read after the witness starts and after the client ends; the state file sits on a tmpfs that goes with the run, so it must be read during the run). Fixtures kept-unprotected-declared-yes (FAIL outcome-mismatch), -declared-no (PASS), kept-protected-no-lease (INVALID no-capture-evidence). 3 runs each: outage-50/80/200 protected yes PASS x9; outage-2000 and fence-standby-killed protected no PASS x6. weather-burst-data (not in the AC list) went sole in 1 of 3 (seed 3, a batch unacked 1011 ms): FAIL 'protected expected yes observed no'; kept declared yes and filed on TASK-0156. Side effect: the early-release plant (fence-standby-killed-unprotected) is now caught by the checker itself (declared no, observed yes) as well as by the rig's sole check. Gate: first run exit 1, 934 s wall at host load 55-78: (1) the plant's expectation (fixed, acceptance commit), (2) migration positive control aborted (migration outlasted the client's transactions after K, a known load-dependent rig abort, cf. hyp evidence E-dcd17162), (3) partition-old-primary-returns delivered one late release after the scenario restored the fenced primary's links 37 ms after the fence (hyp H-f99f0c4f, not from this change). Rerun exit 0, 503 s.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Kept runs declare expect protected yes|no; the checker judges it from the witness's lease the rig logs at the start and end of the run (a term change = not protected): outcome-mismatch on a wrong declaration, INVALID without lease lines. Every fence, partition and weather journey declares it. Fixture pair plus a no-evidence fixture; outage-50/80/200 yes and outage-2000/fence-standby-killed no as declared over 3 runs each; burst-data's 1-in-3 sole flip is now visible and filed on TASK-0156.
<!-- SECTION:FINAL_SUMMARY:END -->
