---
id: TASK-0136
title: >-
  Standby lost: the primary serves on unprotected once the witness names it sole
  holder
status: To Do
assignee: []
created_date: '2026-12-14T22:18:50Z'
labels:
  - mvp
dependencies: []
priority: high
ordinal: 134000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD open decision 2: 'There is no unprotected mode', degrade parked. Today a dead or cut-off standby is an outage with both the guest and its clients healthy (partition matrix: fence-standby-killed, FAIL reply-timeout by declaration): the supervisor exits on the broken link and the gate holds forever. A two-host deployment cannot take the service down for a standby reboot. Symmetric to the standby's claim: on a lost replication link (or a standby that stops acking for a bound) the primary's supervisor claims the next term at the witness; the witness fences the standby (it must never promote on a stale generation), records the primary as sole holder, and only on that grant the supervisor opens the gate and keeps running the guest, reporting 'unprotected'. On a replication-only partition both sides claim; the witness serves claims one at a time, so exactly one wins and the other is fenced. The primary stays unprotected until a standby is seeded again (TASK-0134 and the re-protection task).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 fence-standby-killed redeclared (acceptance/ commit first): the primary serves on, checker PASS, fault -> next reply recorded; fence-witness-unreachable-style case with the standby dead and no witness stays an outage (no grant, no release)
- [ ] #2 Replication-only partition with both nodes alive, 10 runs: one holder every time, never two-emitters; planted 'primary opens the gate without the grant' gives two-emitters or unpromoted-node-emitted, red then green
<!-- AC:END -->
