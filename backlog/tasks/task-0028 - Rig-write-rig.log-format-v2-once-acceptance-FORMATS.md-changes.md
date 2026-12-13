---
id: TASK-0028
title: 'Rig: write rig.log format v2 once acceptance/FORMATS.md changes'
status: To Do
assignee: []
created_date: '2026-12-13T01:52:13Z'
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
- [ ] #1 rig.log written by the rehearsal parses with the v2 reader and the checker still judges it FAIL (reply-timeout, no-promoted-node)
- [ ] #2 A primary that emits after the kill yields an INVALID verdict (primary-emitted-after-kill), not an aborted run
<!-- AC:END -->
