---
id: TASK-0046
title: Dirty bits survive a failed cut; stock migrate refused while tracking
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:34:57Z'
updated_date: '2026-12-13T13:56:19Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 46000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD gap 2. A cut that fails after the bitmap is cleared loses dirty pages, and a stock migrate on the same QEMU turns tracking off without warning. Fix: re-mark the copied pages' dirty bits on failure (one approach, not a full resync), recover instead of ending the run, and refuse migrate while tracking is on. Trap: supervisor.rs advances the cross-check shadow (delta::sync_changed) alongside x-remus-cut whether or not the cut succeeds, so the cross-check is blind to this bug until the shadow advances only on a sealed batch. Use a quiet victim page, because later batches repair tears.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Planted fail-after-clear (a test-only fault knob in x-remus-cut, confirmed by a planted-fail <E> log line); the guest writes a marker to one victim page only in epoch E. The shadow advances only on a sealed batch; at the next cut the cross-check reports zero missed pages and the standby RAM equals the reference copy
- [x] #2 Without the fix, the cross-check prints missed-page <victim gpa> and the oracle names the same GPA (red first)
- [x] #3 gate-check passes on the failed-cut run (E is not released before an ack of a batch covering it) and the stall watchdog stays quiet
- [x] #4 A stock migrate is refused with a named error, and a page written after the refusal is in the next batch (tracking still on); without the refusal, a migrate followed by a cut is caught by the cross-check naming a missed address
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Fork (qemu remus branch, 3 commits so red-then-green is in history): (1) plant-fail-after-clear knob in x-remus-cut (red), (2) re-mark the snapshot's dirty bits in the failure path (green), (3) migration blocker added at the first cut (stock migrate refused while tracking). Supervisor: cross-check compare is read-only; the shadow models the standby and advances by applying the sealed batch; a failed x-remus-cut is retried once in the same stopped window (same gate epoch E, so sch_plug keeps one closed epoch and the gate log stays as is); planted-fail <E> on stdout. Guest knob remus_marker: one quiet marker page, written on the first accepted connection; the rig finds it in the RAM file by its boot pattern. Scenarios poc-c-fail-after-clear and poc-c-migrate-refused (output policy, query loop, oracle + gate-check), acceptance lines first on branch task-0046.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed: branch task-0046-dirty-bits (8db4c74 acceptance, 9ffb299 code), merged --no-ff 63308d5. Fork (qemu remus branch): 85fdd63b0f plant-fail-after-clear knob, 8101c64a77 re-mark the snapshot's pages dirty on failure, 6b164375d2 migration blocker at the first cut. Gate: nix develop -c just e2e on the merged tree (identical to the branch tip) exit 0, selftest 35 checks, 189 unit tests; just lint exit 0 on both branch commits.
Design: recovery is a retry of x-remus-cut in the same stopped window (one retry; a second failure ends the run). Rejected cont-and-cut-later: sch_plug holds one closed epoch, so the next cut would need a second block (second-block-in-flight in the gate oracle and a broken boundary in the kernel); faking the gate log to merge epochs would lie to the oracle. Retry keeps E blocked once and released after the ack of batch E, which covers it. The cross-check shadow now models the standby: delta::changed is read-only and the sealed batch is applied to the shadow, so a page a batch lacks is reported at every later cut until shipped (the old sync_changed advanced it at the failed cut and went blind).
Victim: guest knob remus_marker=1 (remus_wire::marker): one page filled with a boot pattern before the ready line, overwritten once on the first accepted connection; the rig finds it as the one page equal to the boot pattern in the primary's RAM file and passes --victim. Output policy, ID queries are the only output; first query writes the marker. The plant fires at the first cut after the seed whose read-only compare shows the victim changed (the seed itself would otherwise trigger: first red attempt fired at epoch 1 and lost 5230 pages).
AC1 green (target/t46/green-fac-1 and the e2e run): planted-fail 4, victim-shipped 4, cross-check missed none, outcome equal at epoch 10, gate PASS.
AC2 red first (fork at 85fdd63b0f, no re-mark; target/t46/red-fac-3): planted-fail 4; the retried batch lacked 68 pages, cross-check missed counts 68,9,3,1,1,1,1 over epochs 4..10 (later batches repaired the non-quiet ones), missed-page list includes the marker page 0x17ed000; oracle: ram-differs 0x17ed000, exactly 1 page = the marker page.
AC3: gate-check PASS on the failed-cut run (gate.expected poc-c-fail-after-clear PASS); supervisor exits 0 with done 10, no stalled-epoch line (policy output, so the watchdog was running).
AC4 green (target/t46/green-mig-1, e2e): migrate refused with 'x-remus-cut tracks dirty pages; a migration or snapshot would stop that tracking'; marker written afterwards shipped in batch 4, cross-check none, outcome equal. Red (fork at 8101c64a77, no blocker; target/t46/red-mig-1): migrate ACCEPTED, then 'cross-check: epoch 2: 24 page(s) changed since the last cut but not reported dirty: 0x170000 0x1eb000 ...' (supervisor exit 1).
Gotchas: wait_line drops lines of other kinds (a planted-fail before ready would be lost; harmless with the after-seed rule). Run artifacts under target/t46/ (not committed).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
A failed x-remus-cut re-marks the dirty bits it cleared and is retried once in the same stopped window (epoch E blocked once, released after the ack of batch E); the cross-check shadow moves only with sealed batches; the first cut adds a migration blocker so a stock migrate is refused by name. Shown red first and green on poc-c-fail-after-clear and poc-c-migrate-refused (both in e2e, oracle equal, gate PASS). Note: 'the next cut' of AC1 is the in-window retry, not a cut after cont (sch_plug holds one closed epoch).
<!-- SECTION:FINAL_SUMMARY:END -->
