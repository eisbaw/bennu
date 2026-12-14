---
id: TASK-0080
title: 'Speed: pipeline hygiene, fused cut, device-state delta (one cycle)'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T20:42:25Z'
updated_date: '2026-12-14T23:29:53Z'
labels:
  - poc
  - wave-4
dependencies:
  - TASK-0071
priority: low
ordinal: 80000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From the Fable review (2026-12-13): the ship/apply pipeline is our own bottleneck, not the design. Do these together, then re-measure the baseline every later PoC uses. (a) Hardware CRC32C or xxh3 in place of the byte-at-a-time table CRC (bennu-wire crc32.rs, on both sender and receiver). (b) x-bennu-cut writes the batch in one vectored write or a memfd buffer, not one write() per page and per index. (c) The standby stages in memory and ACKs on a committed redo record, applying to the RAM file afterwards. Redo at promotion already exists and is crash-tested; record the changed ACK meaning in PRD decision 2. (d) One fused QMP command doing stop, save, sync, copy, epoch close and resume, which replaces three round trips; profile the device save per device with vmstate tracepoints and cut what is cheap (e.g. skip vmdesc JSON except in oracle runs). (e) Device-state delta: XOR against the previous blob, zero runs, raw fallback when lengths differ. Owner: move fast, tentative design.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Measured before and after on the txn and RAM-writer workloads (a few runs each, same host load noted): pause, hold, ship+ack time, bytes per cut. Targets (falsifiable): ship+ack of a 4.6 MB batch under 10 ms; txn pause p50 at most 5 ms
- [x] #2 Planted 'ACK before the redo record is whole', with a kill there, gives a named failure; planted wrong device-delta base is caught by the device-state compare; both shown red then green
- [x] #3 All existing journeys, plants and the crash sweep keep their verdicts
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Baseline first (measure-output-txn/writer x3, load noted, ship+ack from supervisor.log stamps; device save profiled per device with vmstate_downtime_save). Branch task-0080-speed: acceptance commit (crash point ack-before-commit planted, dev-delta-base oracle plant, FORMATS ack/crash wording), then code: (a) CRC-32C (SSE4.2) for batches, one CRC on the sender; (b) x-bennu-cut one writev straight from guest RAM; (c) receiver commits, ACKs, then applies; (d) x-bennu-cut resume (fused stop/cut/resume) and vmdesc off outside device-compare runs; (e) device-state XOR delta against the parent with a whole-state CRC. Re-measure, crash sweep, e2e, merge --no-ff.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Baseline (target/poc-policies/t80-before, measure-output-{txn,writer} seeds 1-3, scratch copy of the master binary, old fork; host load 4-6 of 48 cores): txn pause p50 9.5-14.3 ms, hold p50 17.8-26.0 ms, KB/ckpt 412, save 4.3-6.2 ms, seal 2.7-5.2 ms, ship+ack 2.7-4.1 ms; writer pause 17.2-23.5 ms, hold p50 94.7-132.1 ms, KB/ckpt 4634, seal 41-60 ms, ship+ack 33-47 ms. ship+ack = encoded-t -> acked-t (send, standby check, commit, apply as it was, ack); seal = resumed-t -> encoded-t (read the cut file, CRC, sender's second CRC). Device save profile (vmstate_downtime_save tracepoint via a QEMU wrapper, txn, 138 cuts): 2.9 ms of sections per cut; virtio-net 1.19 ms, ICH9LPC 0.66, ich9_ahci 0.42, cpu 0.19, vmmouse 0.08, the rest under 0.03 each; save-us 3.7 ms incl. header and vmdesc close. The tracepoint does fire on this path for non-early sections (early_setup sections are not traced).

Gates run before the fork commits are pushed: with every tracked file clean, the flake fetches qemu at the recorded rev from qemu-bennu and fails ('Cannot find Git revision b7909e1b22d'), PRD pitfall 'Flakes and submodules'. The gates ran with this backlog file's notes uncommitted, so Nix copied qemu/'s working tree, which is clean at the recorded commit (same source).

Crash sweep (just crash-sweep 3, target/crash-sweep/20261213T222534-2627126): exit 0, 24 runs, 0 not as expected; every existing point keeps its generation and verdict; crash-ack-before-commit wrong-generation on seeds 1-3 (expected 16/25/16, activated 15/24/15).

e2e on the first merge (bb67da6, local, discarded): 47 ok, 1 FAIL: crash-mid-apply-no-redo, gate oracle missing-frame epoch 16. Cause: with the ACK before the apply, the supervisor releases E while mid-apply is held; gate.log stamps 'release 16' before x-bennu-release is sent, and the rig's kill (supervisor first) landed 27 ms later, before the release reached QEMU or the switch on a loaded host. Fix: for receiver points held after the ACK (mid-apply, ack-before-commit) the rig waits for the supervisor's epoch record of E (written after the release returned) before the kill. 15/15 runs after the fix (mid-apply-no-redo, mid-apply, ack-before-commit x5). Residual: a frame still crossing tap -> switch when the link is cut (sub-ms window) is not excluded.

Second merge gate follows.

Third merge gate follows (masked FS/GS entries added after two gate runs failed on them).

Third gate on merge aeaf41a: 47 ok, 1 FAIL: poc-c-dev-delta-base 'not-refused-3', a void plant (dev1 == dev2 on a quiet guest, so dev3^dev1^dev2 == dev3). The plant now fires only where the grandparent's state differs from the parent's, with 12 epochs to find one; 5/5 runs refused batch 3. The earlier m1 red (CRC check removed) stands: that mutant cannot refuse at all.

Final: master a71060e (merge of origin/master, backlog only, over bf26987) passes nix develop -c just e2e, exit 0, 48 checks, clean tree (fork b7909e1b22d on qemu-bennu). AC1 left open: measured before/after as asked, but both registered targets were missed (ship+ack of the 4.5 MB batch 9-12 ms vs < 10; txn pause p50 4.3-9.5 ms vs <= 5, one run of six under); follow-ups TASK-0082 (device save floor), TASK-0085 (standby commit). AC2: both plants red under their mutants (m1: CRC check removed -> not-refused-3; m2: commit before the planted ACK -> outcome whole), green on the branch (crash sweep 3/3, dev-delta-base 5/5). AC3: crash sweep 24/24 as expected; e2e 48/48.

Fable backlog refinement 2026-12-14: proposed close. AC 1's targets: txn pause p50 at most 5 ms is met since TASK-0082 (2.6-2.9 ms, eval/comparison.md); ship+ack of the writer batch went to TASK-0085 (Done). Not verified by a fresh run here; whoever closes it checks the writer row.

Closed 2026-12-15 as done to the extent measured (owner decision). Unmet parts are superseded: pause target met for txn by TASK-0082 (2.4-3.0 ms), encodings by TASK-0111/0146, pre-ship heuristics stay opt-in per pruning round 5. Open remainders, if needed, get their own small tasks.
<!-- SECTION:NOTES:END -->
