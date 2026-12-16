---
id: TASK-0167
title: Role outcomes as an enum, mapped to exit codes once
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:31Z'
updated_date: '2026-12-16T01:15:50Z'
labels:
  - tidy
dependencies: []
priority: medium
ordinal: 164000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. Role-ending decisions travel as string prefixes through format! chains (qmp::CLOSED, RESYNC, LOST_LEASE, HELLO_REFUSED + contains(STALE_STANDBY), starts_with('stale-term')). A small End enum (Resync, LostLease, PrimaryGone, Fatal(String)) returned by the run functions and mapped in main.rs.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 No exit code or retry decided by string matching on the shipping path; e2e green
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Branch task-0167-end-enum. end.rs: End { Resync, LostLease, PrimaryGone, Fatal } (TASK-0169 adds SelfCheck); main.rs exit_code is the one map to an exit status (0/3/4/0/1); the node agent reads only the code. Removed string decisions: main.rs starts_with(RESYNC|LOST_LEASE) and qmp::is_closed; receiver HELLO_REFUSED + contains(STALE_STANDBY) (judge_hello now returns (behind, why)); the detector thread's starts_with(RESYNC) (it ends the process via Detect::exit = main.rs exit_with); supervisor why.starts_with("stale-term") (witness::Reply::Refused(Refusal) parsed once: stale_lease, holder_age). PrimaryGone: qmp sets a process-wide CLOSED_SEEN where a read sees EOF/reset; supervisor::run maps a Fatal after it to PrimaryGone (every monitor the supervisor holds is the primary's QEMU). Log words (resync-needed, hello-refused) unchanged; stderr now says the kind first (bennu-rig supervise: lost-lease: ...). Gotcha: cmd_supervise/cmd_receive return Result<Result<(), End>, String> (bad command line outer). Limit: rig evidence (fence.rs, reprotect.rs) still reads log words, which is evidence, not a decision.

Review (mped-architect, read-only): no gate-breaking finding; fixed: CLOSED_SEEN was never cleared, so a greeting closed in a retried connect would have turned every later Fatal into PrimaryGone (exit 0); a successful connect now clears it (16e7fd5). Gate: just e2e exit 0, 196 s (load 5-18).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Role outcomes travel as end::End (Resync, LostLease, PrimaryGone, Fatal; SelfCheck from TASK-0169) and main.rs's exit_code maps them to exit statuses once; no exit code or retry is decided by matching error text on the shipping path (supervisor, receiver incl. its detector thread, witness reply, main). e2e green.
<!-- SECTION:FINAL_SUMMARY:END -->
