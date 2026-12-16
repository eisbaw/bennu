---
id: TASK-0175
title: >-
  Drawn witness blips heal on a client ack: a slow ack's lease read during the
  blip deadlocks the run
status: Done
assignee:
  - '@claude'
created_date: '2026-12-16T02:34:33Z'
updated_date: '2026-12-16T07:50:18Z'
labels:
  - hardening
  - rig
dependencies: []
priority: medium
ordinal: 171000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found by TASK-0155 (eval-fused-kv-m8192-100m-ls*, seed 1). The seed's schedule cuts primary-wit and standby-wit on ack 1 and restores them on acks 3 and 4. On a 100 Mbit replication link the kv workload's acks take over 50 ms (126 ms seen), so the supervisor reads the lease before it releases (TASK-0158); the witness is cut, so the reply is held, ack 2 never comes, the restore never fires, and the client times out (exit 1, 'lease-failed ... connection timed out' every 1.3 s). By design a held reply waits for the witness (PRD decision 15 limits); the rig's schedule must not make the witness's return depend on that reply. Also: at 100 Mbit the kv workload's steady replication (about 0.5-1 MB per cut) exceeds the link, so acks stay slow.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 witness blips in a drawn schedule heal on time (or on an event that does not need a released reply); eval-fused-kv-m8192-100m-ls2 seed 1 no longer times out on a held reply
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Heal drawn witness flaps on time (FLAP_MAX after the cut) in wait_kill_ack, restore on ack skipped when already up; biting scenario witness-flap-heals in e2e.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Rig fix, product untouched: holding output while the witness cannot be asked is PRD decision 15. wait_kill_ack restores a link it cut once cut for schedule::FLAP_MAX (200 ms; above the 50 ms holder timeout), and skips a drawn restore whose link is already up (Rig tracks cut links and since when; heals only links this wait cut, so a fence case's own cuts are never healed). Reproduced on the old rig: eval-fused-kv-m8192-100m-ls2 seed 1 'client ended timeout after 1 acks' (load ~80). Fixed: seed 1 passes (lease-failed once, released on the retry 1 s later; longest send->ack 1.49 s against the eval client's 10 s timeout); seeds 2-5 pass (load 56-80). Biting check witness-flap-heals (e2e): kv, 1 Gbit, 60 ms RTT so every release reads the lease, primary-wit cut on ack 1, restore drawn on ack 3; asserts link-up before ack 3 and a lease-failed. Heal disabled (FLAP_MAX 1 h = restore on ack only): client timeout after 1 ack (red); with the heal 3/3 green at load ~100. Gate on 1ecb017: just e2e exit 0, wall 315 s, load 122 -> 21 (66 checks). Note: a held reply under a flap costs about 1.3 s (300 ms lease timeout + the 1 s retry of --unprotected-after); journeys' 1.5 s client timeout would be tight if a clear-link journey ever got acks over 50 ms.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Drawn witness flaps heal on their ack or after 200 ms cut; a slow-ack primary's held reply no longer deadlocks the run (100m seed 1 passes; witness-flap-heals in e2e, red without the heal).
<!-- SECTION:FINAL_SUMMARY:END -->
