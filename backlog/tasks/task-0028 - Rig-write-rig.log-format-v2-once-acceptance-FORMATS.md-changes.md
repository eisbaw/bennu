---
id: TASK-0028
title: 'Rig: write rig.log format v2 once acceptance/FORMATS.md changes'
status: Done
assignee: []
created_date: '2026-12-13T01:52:13Z'
updated_date: '2026-12-13T04:01:00Z'
labels:
  - hardening
  - wave-1
dependencies:
  - TASK-0005
ordinal: 28000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
The harness owner announced rig.log changes (kill <node> after-ack <seq>, dead <node> instead of pid-gone, emitted-after-kill for every manifest node after the query, query start/done stamps, non-decreasing stamps). crates/remus-rig writes v1 today: after-ack goes into a note (Rig::kill_node), pid-gone is one site in kill_node, the capture evidence is one place (Rig::log_capture_evidence). Conflict to resolve in the format: v1 stamps first-reply-after-kill with the frame time, which can precede pid-gone; Rig::append refuses a decreasing stamp, so a run where the primary leaks after the kill aborts instead of producing INVALID evidence (seen by QA with the NIC detach removed).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 rig.log written by the rehearsal parses with the v2 reader and the checker still judges it FAIL (reply-timeout, no-promoted-node)
- [x] #2 A primary that emits after the kill yields an INVALID verdict (primary-emitted-after-kill), not an aborted run
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Absorbed by TASK-0006 v2 (merge adbf310, code 241bd64): kill_node writes 'kill <node> after-ack <seq>' and 'dead <node>'; first-reply-after-kill is stamped when written with the frame time as a field, so Rig::append's non-decreasing check can no longer abort a run. AC1: just e2e selftest rehearsal parses with the v2 reader and asserts FAIL (reply-timeout, no-promoted-node); green on the merge. AC2: manual experiment with the NIC detach removed in kill_node: 'remus-rig scenario rehearsal' produced verdict INVALID 'primary-emitted-after-kill 5 frames from primary after the kill' and a complete rig.log (first-reply-after-kill primary with frame time before the dead stamp), instead of an append error. The experiment is not a lasting test; TASK-0032 makes the summariser pure and tests the leak case.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
rig.log v2 writer landed with TASK-0006 v2; rehearsal evidence passes the v2 checker (gate) and a leaking primary yields INVALID instead of an aborted run (manual experiment; automated test in TASK-0032).
<!-- SECTION:FINAL_SUMMARY:END -->
