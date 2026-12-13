---
id: TASK-0069
title: >-
  Checker: judge partition and fence runs (fence event, delivered-frame
  emitters, two-emitters, promoted-before-kill)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T18:01:13Z'
updated_date: '2026-12-13T18:43:52Z'
labels:
  - harness
  - wave-3
dependencies: []
ordinal: 69000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The acceptance checker cannot judge wave-3 runs. A run without a kill is INVALID (no-kill), any frame from the primary after the kill is INVALID, and two_emitters is only a rig-summary line that remus-harness never reads. The capture sits on the switch port in front of the cut, so a fenced primary still trying to send would count as an emitter. This is acceptance-format work: an acceptance-only commit merged with --no-ff (decision 11). It absorbs TASK-0035 AC1 (promoted-before-kill) and AC2.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 A 'fence <node>' rig event can stand in for kill as the authority change; a manifest can declare a case's expected {promoted node | none, delivered emitters, serving node queried}
- [x] #2 Emitters are judged on delivered frames only (frames on a port not cut at that moment, with cut intervals from the rig log); fenced-node attempts are reported as information only
- [x] #3 New FAIL rules two-emitters <a> <b> and promoted-before-kill (promoted is derived by the rig from the standby's RARP in the capture or its own query-status poll, never from the promoter's self-report); fake fixtures for each rule assert the reason
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Branch task-0069-checker. Formats: rig log v3 (fence <node>; link-down <link> after-ack <seq> as the fault trigger of a fence run; promoted <node> rarp|query-status <seen-t>, observed by the rig), manifest v2 (expect promoted/emitters/serving), new evidence file guest-frames v1 (per-frame guest-MAC capture with node+link, captured links, until). Checker: authority change = kill or fence of the primary; frames mode judges emitters on delivered frames (cut intervals from link-down/link-up); new FAIL two-emitters, promoted-before-kill, outcome-mismatch. Summary mode (old logs) unchanged. Rig writes guest-frames instead of summaries, v3/v2 headers, link-up stamped before tc, fence_node helper, first_rarp helper. acceptance-only commit first, code commit, merge --no-ff, nix develop -c just e2e on the merge.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Design notes: (a) Two evidence modes keyed off the rig log version: v2 (summaries in rig.log) is judged byte-for-byte as before; v3 needs guest-frames and has no summaries. Chosen over writing both so there is one source of truth per run. (b) Kill runs keep primary-emitted-after-kill on captured frames (delivered or not), so the planted no-op kill (which logs cuts it did not make) stays INVALID primary-emitted-after-kill alone; first reply uses delivered frames, reply-present check uses captured frames, which kept that journey's codes unchanged. (c) The rig-form 'promoted' before the kill stays INVALID (rig bug); only the observed form (rarp/query-status) is FAIL promoted-before-kill. (d) Rejected: a verdict v3 line for undelivered attempts (would rewrite every expected.verdict); stderr info instead. (e) Rig::restore now stamps link-up before tc del (logged cut window inside the real one), which also removed the links scenario's manual restore_t. (f) capture::first_reply_after removed (unused); capture::two_emitters now delegates to remus_harness::guest_frames::two_emitters. Commits: 493829d (acceptance), 4537647 (code). Extras filed: TASK-0070 (parked).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Checker judges partition and fence runs. Rig log 3: 'fence <node>' as the authority change, 'link-down <link> after-ack K' as a fence run's fault, 'promoted <node> rarp|query-status <seen-t>' observed by the rig. Guest frames 1 (per-frame capture); emitters, first reply and two-emitters use delivered frames only (rig-log cut windows); fenced attempts are stderr info. Manifest 2 'expect promoted/emitters/serving'. New FAIL two-emitters, promoted-before-kill, outcome-mismatch; 11 fixtures; all old fixtures and journeys unchanged. Commits 493829d (acceptance), 4537647 (code), merge e436f4e; e2e exit 0 on that tree. Gaps: runs without an authority change (TASK-0067 note), cross-checks parked in TASK-0070.
<!-- SECTION:FINAL_SUMMARY:END -->
