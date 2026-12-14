---
id: TASK-0105
title: 'e2e budget headroom: the rig run took 590 of 600 s at host load ~100'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T03:13:32Z'
updated_date: '2026-12-14T07:05:29Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 104000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
On merge 27fba23 the selftest rig run took 590 s against the 10 min budget (Justfile e2e) with the host at load 90-116 from other jobs; about 363 s on a quieter host earlier the same day. The PoC-G journeys (TASK-0076) add about 90 s (1 s cuts, 1.2 s delay, kill on ack 6; their planted window must be one cut period, as at 300 ms an e2e at load 116 voided the plant). Options: run independent journeys in parallel, shorten the PoC-G journeys with a TCP-only delay (heartbeats unshaped) so the seed is not slowed, or drop journeys whose bite another covers. Also seen once at load: poc-a2-oracle and poc-a2-drop-page torn-cut failures (hyp E-5a5f297b), 14/14 standalone.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 e2e passes with clear headroom; measured time and host load recorded
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Moved the PoC-G journeys (pocg-inflight, pocg-release-next) out of the selftest into 'just pocg' (each asserts its verdict, then replay must reproduce it). PoC-G is parked as dominated (TASK-0076). Every other journey stays. Measured on branch task-0105-headroom: nix develop -c just e2e exit 0, 450 s wall in total, rig selftest 409 s of the 600 s budget, host load 1-min 62.7 before / 48.9 after (5-min about 58), 48 CPUs. That is lower than the load 90-116 of the 590 s run; at load ~100 expect about 590 - 90 = 500 s, so headroom there is ~100 s, not 190. just pocg: exit 0, 161 s wall including the guest build check. The torn-cut flake (hyp E-5a5f297b) was not seen.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-G journeys moved from just e2e to just pocg; e2e rig run 409 s of 600 at load ~60.
<!-- SECTION:FINAL_SUMMARY:END -->
