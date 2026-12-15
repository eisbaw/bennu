---
id: TASK-0167
title: Role outcomes as an enum, mapped to exit codes once
status: To Do
assignee: []
created_date: '2026-12-15T19:46:31Z'
labels:
  - tidy
dependencies: []
priority: medium
ordinal: 164000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. Role-ending decisions travel as string prefixes through format! chains (qmp::CLOSED, RESYNC, LOST_LEASE, HELLO_REFUSED + contains(STALE_STANDBY), starts_with('stale-term')). A small End enum (Resync, LostLease, PrimaryGone, Fatal(String)) returned by the run functions and mapped in main.rs.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 No exit code or retry decided by string matching on the shipping path; e2e green
<!-- AC:END -->
