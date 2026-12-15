---
id: TASK-0135
title: 'Output flows until the first cut: no hold through the seed'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T22:18:48Z'
updated_date: '2026-12-15T22:31:39Z'
labels:
  - mvp
  - perf
  - fable-review
dependencies: []
priority: high
ordinal: 133000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Fable review 2026-12-14 (code read; the eval note 'What the seed still costs' says the same). filter-bennu holds from the moment it is installed, and the rig installs it before the supervisor's live seed (poc.rs install_gate, rejoin.rs gate_install_queue before start_supervisor). So every reply waits for the whole seed plus the first cut's ack: 0.7-1.1 s for a guest that wrote 160 MB, and it grows with the RAM written over the link rate (a guess for scale: 8 GiB written over 1 Gbit is about a minute of held output) at first protection and at every re-protection after a failover. The hold buys nothing there: until generation 1 is committed nothing is promotable, and the guest was serving unprotected a moment earlier. Change: the queue passes frames until the session's first cut closes its epoch; from that cut on it holds as today. Needs an acceptance/ change first (the gate oracle must treat frames stamped before the first cut's close as unprotected, not early-frame).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 rejoin-full-m8192 and a first protection with --live-seed: the client's longest reply gap across the seed is within 2x the steady hold p99 of the same run (before: about the seed total), 3 runs, numbers in eval/comparison.md
- [x] #2 Planted: the queue stays open one epoch too long (a frame of the epoch after the first cut leaves before its ack): early-frame, red then green
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Pinger (ICMP echo from the client ns, sequential) across the seed in live-seed eval runs and rejoin; measure before at 128 MiB and 8 GiB. 2. acceptance: gate log 'hold' event (queue starts passing; epoch-1 frames before hold are unprotected), fixtures. 3. Code: rig creates filter-bennu with status off; supervisor turns it on (qom-set) right before its first cut and logs hold; plant late-hold (hold before the second cut) -> early-frame. 4. Measure after; PRD/FORMATS/eval notes.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed: the rig adds filter-bennu with status off; the supervisor switches it on (qom-set, logged 'hold') right before its first cut (gate_io Gate::hold). No QEMU change (netfilter status is stock; filter-bennu refuses only switching off). Oracle: frames of epoch 1 emitted before 'hold' are unprotected (FORMATS 'Unprotected frames'); only epoch 1 is excused. Measured with a new pinger (bennu-rig pinger, ICMP to the guest across the seed, seed-hold file), eval/comparison.md 'Output through the seed': longest wait before/after 128 MiB 689-822 -> 0.4-4.8 ms; 8 GiB 1241-1819 -> 131-133 ms; rejoin-full 334-1057 -> 0.9-7.5; rejoin-full-m8192 666-876 -> 59-102. AC#1 met at 128 MiB, NOT at 8 GiB: the 59-133 ms left is x-bennu-seed-pass pass 1 holding QEMU's main loop 111-135 ms (dirty sync + 2M-page index scan), not the gate (every longest echo was sent within ms of that QMP call). AC#2: poc-c-late-hold gives early-frame epoch 2 in 3/3, poc-c PASS 3/3; kept out of just e2e (budget), runnable as a scenario. Gotcha: in a before-run the pinger hit the documented install-window gap (unknown-frame); with the queue installed passing the window is microseconds. Rejoins have no steady client: their steady reference is the eval rows. policy-report run line now prints hold p99.

Follow-up for the 8 GiB residue: see the task 'Seed pass 1 holds QEMU's main loop' (filed on merge). Merged 86b5119; left In Progress since AC#1 holds at 128 MiB only.

Follow-up is TASK-0152.

COMPASS review 2026-12-16 (549de2d). Closed: AC1 met at 128 MiB; the 8 GiB remainder (seed pass holds the main loop 111-135 ms) is TASK-0152.
<!-- SECTION:NOTES:END -->
