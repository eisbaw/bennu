---
id: TASK-0168
title: >-
  One BennuSession in the fork; the supervisor takes the epoch from the cut
  reply
status: To Do
assignee: []
created_date: '2026-12-15T19:46:33Z'
updated_date: '2026-12-16T04:39:05Z'
labels:
  - tidy
dependencies: []
priority: medium
ordinal: 165000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. Session state (standby identity, generation base, blocks shipped, last-cut set, countdown, epoch base) is five statics in bennu.c, three in filter-bennu.c, a supervisor mirror (gate::Plug) and a store directory, each with its own reset list; bennu_blocks_shipped doubles as 'a first cut happened'. One struct zeroed by x-bennu-restart, its id echoed in cut replies and the hello; the supervisor stops counting epochs (deletes starting_at, the fatal closed_by_cut/queue_state equality checks, new_session's field list); refuse more unacked cuts than configured. A gate mode switch becomes an epoch boundary so the released watermark only rises and all filters flush.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Re-seed, rejoin and failover-cycles journeys PASS with the supervisor holding no epoch counter of its own; fork has one session struct
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0139/0162: x-bennu-cut and x-bennu-release now take boxed QAPI argument structs (BennuCutArgs, BennuReleaseArgs) so their plant members can be conditional on CONFIG_BENNU_PLANTS; a session id echoed in cut replies goes into BennuCut (a plain member). The rig's plant journeys need the dev build (--enable-bennu-plants).
<!-- SECTION:NOTES:END -->
