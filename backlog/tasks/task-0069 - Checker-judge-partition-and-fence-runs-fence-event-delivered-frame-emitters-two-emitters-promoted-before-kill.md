---
id: TASK-0069
title: >-
  Checker: judge partition and fence runs (fence event, delivered-frame
  emitters, two-emitters, promoted-before-kill)
status: To Do
assignee: []
created_date: '2026-12-13T18:01:13Z'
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
- [ ] #1 A 'fence <node>' rig event can stand in for kill as the authority change; a manifest can declare a case's expected {promoted node | none, delivered emitters, serving node queried}
- [ ] #2 Emitters are judged on delivered frames only (frames on a port not cut at that moment, with cut intervals from the rig log); fenced-node attempts are reported as information only
- [ ] #3 New FAIL rules two-emitters <a> <b> and promoted-before-kill (promoted is derived by the rig from the standby's RARP in the capture or its own query-status poll, never from the promoter's self-report); fake fixtures for each rule assert the reason
<!-- AC:END -->
