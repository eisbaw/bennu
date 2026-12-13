---
id: TASK-0032
title: 'Hardening: rig capture artifacts and pure summariser'
status: Done
assignee: []
created_date: '2026-12-13T04:00:46Z'
updated_date: '2026-12-13T17:53:51Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 32000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Deferred from the TASK-0006 deep gate. (1) Keep the pcaps in the run's artifact directory so a capture summary can be re-derived and audited. (2) Make the capture summariser (first-reply-after-kill, emitted-after-kill from Seen frames) a pure function with unit tests over synthetic frames, including a primary that leaks after the kill (TASK-0028 AC2 was shown by a manual experiment, not a test).
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0008: (1) pcaps are already kept per link in the run's capture/ dir, and artifacts::gaps (crates/remus-rig/src/artifacts.rs) now fails a journey run that lacks any of them. (2) A primary that leaks after the kill is now a lasting gate test end to end: scenario unprotected-noop-kill (rig logs the kill, does nothing) must give INVALID primary-emitted-after-kill (acceptance/journey.expected). The pure summariser unit test over synthetic frames is still open.

TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0036. Item (1) pcaps kept per link is done (TASK-0008, artifacts::gaps); item (2), the pure capture summariser with unit tests over synthetic frames, is the prerequisite TASK-0036 already names.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0036: Item (1) pcaps kept per link is done (TASK-0008, artifacts::gaps); item (2), the pure capture summariser with unit tests over synthetic frames, is the prerequisite TASK-0036 already names.
<!-- SECTION:FINAL_SUMMARY:END -->
