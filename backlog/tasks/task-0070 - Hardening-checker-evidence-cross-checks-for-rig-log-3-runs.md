---
id: TASK-0070
title: 'Hardening: checker evidence cross-checks for rig log 3 runs'
status: To Do
assignee: []
created_date: '2026-12-13T18:38:24Z'
updated_date: '2026-12-14T22:20:51Z'
labels:
  - hardening
  - wave-3
  - parked
dependencies: []
priority: low
ordinal: 70000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Gaps left by TASK-0069 (FORMATS Known gaps): (1) an observed 'promoted <node> rarp <t>' is not cross-checked against a RARP frame in guest-frames (kind 'other' does not distinguish RARP); (2) a client that got replies after the kill while no reply frame was delivered per the rig log (a logged cut that did not happen) is not flagged; (3) observed promoted seen-t is not checked to be at or before its stamp; (4) undelivered-after-kill is stderr only, not in the verdict file, so replay and run directories do not keep it.
<!-- SECTION:DESCRIPTION:END -->
