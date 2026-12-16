---
id: TASK-0176
title: Restarted primary node holding the lease boots a fresh guest
status: Done
assignee:
  - '@claude'
created_date: '2026-12-16T04:07:03Z'
updated_date: '2026-12-16T05:19:52Z'
labels:
  - mvp
  - safety
dependencies: []
priority: high
ordinal: 172000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Found in TASK-0139. node::decide makes a node primary whenever the lease names it, and serve_primary boots a fresh guest. A node whose agent was restarted (systemd Restart=on-failure) while the witness still names it (its standby not yet promoted, or the witness unreachable from the standby) boots an empty guest as primary under the old term: the replicated state on the standby is then either taken over by a failover racing it or overwritten by a re-seed from the empty guest, and a client connection may see a RST from the fresh guest. Mitigation today: RestartSec=5 in bennu-node.service, longer than a failover, so the lease has moved by the time it restarts. Not a guarantee: with the witness unreachable from the standby there is no failover and the restart boots fresh. Design a rule (e.g. a node only boots a fresh guest under a term it was never protected in, recorded by the witness), and a journey that restarts the primary node at once.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 A journey restarting the primary node immediately after its supervisor is killed never boots a second guest while the standby holds the state (checker PASS, no fresh-guest RST)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Rule: a primary-configured node boots a fresh guest at most once, recorded in <dir>/booted (synced) before the boot; a node that finds the record comes up a standby whatever the lease says (any later term descends from a guest that existed, so a fresh boot there is always wrong). Journey failover-restart-now: kill -9 the primary's supervisor, restart the node at once with the standby's witness link cut (so the lease still names the restarted node), restore it once the node chose its role: the standby promotes, the restarted node never runs a guest, re-protected; checker PASS. Plant (config plant fresh-boot: ignore the record) must go red. Then decide RestartSec.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Rule: a primary-configured node boots a fresh guest only once, recorded in <dir>/node-<name>.booted (file + dir synced) before QEMU starts; a node that finds it comes up a standby whatever the lease says (node::decide gains 'booted'). Rationale: every term after the first descends from a running guest (promotion or sole), so a later fresh boot is always wrong; no witness/protocol change. Rejected: witness-side record (state format + wire change for the same rule); 'boot only under term 1' (misses the main case, a restart at term 1); having the booting primary take term 2 sole before boot (ripples through every journey's term expectations, and a term-1 standby would be refused stale at its first failover). Journey failover-restart-now (e2e): kill -9 the supervisor on ack K with standby-wit cut so the lease still names the restarted node, restart at once, restore once it chose its role: booted-before term 1, standby promoted (~1.3 s after the kill incl. the deliberate witness cut), restarted node re-seeded (resync from term 1 -> 2), its QEMU never ran, checker PASS. Without the rule (decide ignoring the record, run by hand): chose primary term 1, booted fresh, the standby never promoted ('standby not running within 10s of the kill'). Plant failover-restart-now-fresh-boot (config 'plant fresh-boot') keeps that red control in e2e; release-check gains the 'fresh-boot' fingerprint. RestartSec 5 -> 1 (no safety role left; 1 s like the witness, under systemd's start limit). Operator cold start (both nodes lost the guest): move the record away; if the lease names the standby-config node a witness reset is also needed (unchanged limit). Known gaps: a node whose dir is wiped (reinstall) loses the record and boots fresh if the lease names it; the record also blocks a deliberate re-deploy until moved.

Review (mped-architect) fixes in 00d9960: restarted node's QEMU watched from restart to re-seeding; two-emitter check on the return; plant asserts planted-fresh-boot (keyed on the plant). RestartSec kept at 5 s: 1 s would trip systemd's start limit (5 in 10 s) on a node that fails at once; the unit comment now says safety no longer rests on it. Rejected review point: p's links are cut, by the witness's fence at the grant (the first green run's INVALID kill-incomplete showed exactly that). Gates on 00d9960: e2e exit 0, 221 s, load 4.4->5.3; release-check exit 0 (fresh-boot fingerprint absent from the package); units-test exit 0.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
A primary-configured node boots a fresh guest only once (synced boot record <dir>/node-<name>.booted); restarted, it comes back a standby whatever the lease says and the standby holding the state takes over through the witness. failover-restart-now (e2e) PASS; same journey with the rule disabled is red (no failover, fresh guest serves); plant failover-restart-now-fresh-boot keeps the red control. RestartSec stays 5 s, no longer a safety mechanism.
<!-- SECTION:FINAL_SUMMARY:END -->
