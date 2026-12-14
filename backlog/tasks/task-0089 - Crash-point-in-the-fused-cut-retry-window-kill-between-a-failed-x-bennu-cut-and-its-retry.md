---
id: TASK-0089
title: >-
  Crash point in the fused-cut retry window (kill between a failed x-bennu-cut
  and its retry)
status: To Do
assignee: []
created_date: '2026-12-13T22:58:57Z'
updated_date: '2026-12-14T22:20:54Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
priority: low
ordinal: 88000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
From TASK-0083 (which took TASK-0060's retry part). poc-c-production fails one fused cut after the bitmap was cleared and retries it unfused; the run then fails over after the retry. A kill between the failed cut and the retry (VM stopped, bits re-marked, nothing shipped) is not swept: expected generation is the parent, as mid-cut. Needs a supervisor hook in cut_fork's Err branch and a crashpoint.expected line.
<!-- SECTION:DESCRIPTION:END -->
