---
id: TASK-0169
title: >-
  Explicit phase (seeding, protected, unprotected) owned by the supervisor;
  error policy by class
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:35Z'
updated_date: '2026-12-16T01:20:19Z'
labels:
  - tidy
dependencies: []
priority: medium
ordinal: 166000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. Consumers infer the phase from parent == 0, held == 0 or first. Make it explicit, carried in the heartbeat and status; live seed the only seed on the node path (a stopped whole-RAM seed costs ~3x guest RAM on tmpfs and heap). Classify errors at the top of supervisor::run: standby-lost -> unprotected via the witness; primary-lost -> exit; evidence or self-check -> degrade and report (today the stall watchdog, log write errors, epoch equality checks and a dirty ROM block all exit holding).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 No held==0/parent==0 phase inference left on the shipping path; a planted self-check failure degrades and reports instead of exiting with the gate holding
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Branch task-0169-phase. phase.rs Phase {Seeding, Protected, Unprotected}; supervisor's static PHASE, one writer enter(): Seeding at each session start, Protected on the seed's ack, Unprotected on the sole grant; set before the heartbeats start (start sole: unprotected). Heartbeat 'hb <seq> <t> <stall> <phase>' (receiver logs primary-phase before cause in suspected/detected; the witness ignores it); a 4-field beat from an older sender is rejected (no rolling upgrade). Status file: role, term, phase, protected (yes iff phase protected), and 'degraded <why>' from a failed self-check until the next standby's session starts. Replaced: the 'first' seed trigger and every f.parent==0/!=0 test in cut_fork (seed flag) and the seed allowance. Kept: the receiver's 'held == 0: nothing to promote' (its own store, not the primary's phase).
Error policy: standby lost -> sole (unchanged); primary lost -> End::PrimaryGone; self-check (stall watchdog -> End::SelfCheck) on a primary serving under a witness, without PoC-G pipelining -> self-check-failed logged, sole claim, gate open after the grant, status degraded, re-protection as after a lost standby; else ends holding as before. Evidence (log write) errors: node logs bounded since TASK-0164; rig complete logs still end the run. Only the stall watchdog is classified as a self-check: the other epoch-equality checks sit on PoC-A/PoC-G/plug-gate paths.
Planted self-check: fence-self-check (trigger blinded on ack K, rig log event 'plant primary-supervisor blind-trigger after-ack K' (new rig-log event, FORMATS.md), policy output pinned: output-bg's background cut released the held reply before the 1 s watchdog) PASS 3/3, degraded then re-protected under term 2; red control fence-self-check-never (--unprotected-after never: ends holding, node ends, standby takes over) FAIL outcome-mismatch outcome-mismatch reply-not-via-promoted 3/3. Gotcha: --reprotect-ms never is refused by the standby node's start-sole check, hence a one-shot plant. e2e runs fence-self-check in the timed lane; just self-check runs both. Review (mped-architect): fixed pipelined degrade and start-sole phase; noted: degrade now also replaces the stall-watchdog exit in poc.rs Production/Detect runs. Gate: just e2e exit 0, 234 s (load 8-19), 57 checks.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
The supervisor owns an explicit phase (seeding, protected, unprotected), carried in the heartbeat and the status file; no parent==0/first phase inference left in the supervisor. Errors by class: standby lost -> unprotected via the witness, primary lost -> exit, failed self-check -> degrade (sole grant, gate open, reported in log and status) instead of exiting holding; planted self-check red (old behaviour: a needless failover) then green, 3 runs each. e2e green.
<!-- SECTION:FINAL_SUMMARY:END -->
