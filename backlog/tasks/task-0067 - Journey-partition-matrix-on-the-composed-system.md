---
id: TASK-0067
title: 'Journey: partition matrix on the composed system'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T17:56:04Z'
updated_date: '2026-12-14T22:08:06Z'
labels:
  - journey
  - wave-3
dependencies:
  - TASK-0066
  - TASK-0061
ordinal: 67000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Run every single-link partition and node kill on the composed system (fork cut, filter-remus gate, output-bg default, detector, witness, fence). Cases: primary killed; primary isolated from clients; replication link down; standby killed; witness down; primary-witness link down; the old primary returning after promotion (heal the replication link); QEMU dies while the supervisor lives (heartbeats continue: show or state it). Each case's expected outcome goes in the manifest before running. Covers one standby kill, not TASK-0060's full receiver crash-point sweep. Reseeding a fresh standby while the primary runs (re-protect) is wave 4.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Each case's manifest declares {promoted node | none, delivered emitters, serving node queried}, and the checker (from TASK-0069) matches it; about 3 runs per case, outside the gate
- [x] #2 Old primary returns after promotion: it does not emit (fenced, or no ack and no grant); checker PASS
- [x] #3 One partition case and its plant are in just e2e
- [x] #4 Checker extension for cases where the primary keeps authority (standby killed, witness down, primary-witness cut, primary cut from clients without takeover): today they are INVALID no-kill; the manifest's expect lines judge them, with fixtures asserting the reason
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0069: (1) Manifest 2 carries 'expect promoted <node>|none', 'expect emitters <nodes>|none', 'expect serving <node>|none'; the checker gives FAIL outcome-mismatch per differing field, judges the serving node's query, and needs guest-frames (rig log 3). (2) Gap: every run needs an authority change (kill or fence of the primary). Cases where the primary keeps authority (standby killed, witness down, primary-witness link down, primary isolated from clients without takeover) are INVALID no-kill today. They need a checker extension: take the reference instant from the triggered fault (kill of another node or a link-down with after-ack) when no kill/fence of the primary exists, and allow 'expect promoted none' with serving primary. (3) An expected outage (client times out) is not an 'expect' field: record it as FAIL reply-timeout in journey.expected. (4) The old-primary-returns case: heal with Rig::restore (link-up now stamped before tc, so a frame at the restore counts delivered); a returning primary that emits gives FAIL two-emitters primary standby.

forward-carried from TASK-0065: (1) Detection journeys poc-detect / poc-detect-early-detector exist (Mode::Detect/EarlyDetector in poc.rs, C_CHECKED); the partition matrix can reuse them with a witness and fence. (2) Measured on a loaded host: last heartbeat -> detected 50-51 ms, kill -> cut 13-73 ms (spawned tc), kill -> promoted 84-227 ms, kill -> next reply 239-282 ms; the e2e asserts kill -> promoted <= 250 ms, a thin margin under heavy load (TASK-0073). (3) Blind spot: heartbeats come from the supervisor, not the guest; a hung QEMU with a live supervisor is never detected (TASK-0072); include that cell or name it. (4) A replication-only partition with both hosts client-reachable: the standby detects and promotes in ~50 ms while the primary's supervisor exits on the broken link and its gate holds all output, so two-emitters should not arise from the primary unless it releases already-acked epochs after the standby's RARP; check delivered frames, not reports. (5) Heartbeats are unauthenticated UDP (TASK-0074).

forward-carried from TASK-0066: (1) crate::fence (fence.rs) has the witness+fence composition to reuse: Rig::start_fence_agent(no_cut), start_witness (lease on a rig tmpfs), receiver --witness ADDR --term 1 --node standby, fence_manifest with expect lines; cases Partition, DelayedAck, StandbyKilled, WitnessUnreachable, GrantBeforeFence. (2) Standby killed and witness unreachable are INVALID no-kill by design today (rig checks in the run: outage_check, no-grant/no-frame check); the checker extension in the TASK-0069 note is still needed to judge them. (3) Rig::cut is now idempotent (qdisc replace), so a fence re-cuts an already-cut link and logs link-down again. (4) Not yet covered: witness down (process gone, not link), primary-witness link down (the primary never talks to the witness: nothing happens, by design), old primary returning after promotion (heal: the fenced primary's late release is dropped only while its port stays cut; restoring primary-up lets held/late frames out -> two-emitters unless it is killed or reseeded first). (5) A standby refused or unable to claim never acks again (TASK-0093).

Implemented (branch task-0067-partition). Checker: kept runs (FORMATS.md): no kill/fence of the primary + 'expect promoted none' -> the kill is the after-ack line (kill of another node, link-down, freeze); kill-incomplete and primary-emitted-after-kill skipped; fixtures kept-pass, kept-outage, kept-output-without-ack, kept-standby-promoted, kept-no-trigger. Rig: fence.rs Case::{PrimaryKilled, QemuDies, ClientCut, WitnessKilled, PrimaryWitnessCut, OldPrimaryReturns}, Case::outcome() declares the manifest's expect lines for every fence case (outage cases now none/none/none); Rig::kill_qemu_only; the standby's RARP is logged as promoted whenever seen. Matrix, seed 1, 3 runs each, all as declared (table in eval/comparison.md 'Partition matrix'): primary killed PASS, QEMU dies PASS (silent-bound, 204-233 ms), repl cut PASS, client cut FAIL reply-timeout (outage, TASK-0132), standby killed FAIL reply-timeout, its unprotected plant FAIL outcome-mismatch, witness unreachable FAIL reply-timeout, witness killed PASS (primary serves), primary-witness cut PASS, old primary returns PASS (72 acks, ~60 after the heal, nothing from the old primary). QEMU-dies: the supervisor exits with QMP, so heartbeats stop; no 'heartbeats continue' case exists today (TASK-0133). e2e: fence-standby-killed + its plant (now checker-judged) and partition-old-primary-returns added. Known gap: a kept outage judges emitters from the fault, so an ack in flight at the fault could release one epoch after it (false FAIL, never false PASS); not seen in 9 outage runs plus gates.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Kept runs in the checker (FORMATS.md, 5 fixtures); partition-* cases plus the fence journeys declare outcomes; matrix 3 runs per case all as declared (eval/comparison.md 'Partition matrix'); partition-old-primary-returns and the checker-judged fence-standby-killed + unprotected plant in e2e. Merged eec9069, gate exit 0 in 593 s. Findings: TASK-0132, TASK-0133.
<!-- SECTION:FINAL_SUMMARY:END -->
