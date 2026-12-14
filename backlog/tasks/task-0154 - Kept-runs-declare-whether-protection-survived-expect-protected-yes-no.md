---
id: TASK-0154
title: 'Kept runs declare whether protection survived: expect protected yes|no'
status: To Do
assignee: []
created_date: '2026-12-14T23:27:24Z'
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
- [ ] #1 Fixture pair: a kept run that ends unprotected with 'expect protected yes' is FAIL outcome-mismatch, with 'no' PASS; every weather-* and partition-* case declares the field
- [ ] #2 After TASK-0136 and TASK-0150: outage-50/80/200 redeclared ride-out protected yes, outage-2000 and fence-standby-killed serving primary protected no; 3 runs each as declared, or the mismatches filed
<!-- AC:END -->
