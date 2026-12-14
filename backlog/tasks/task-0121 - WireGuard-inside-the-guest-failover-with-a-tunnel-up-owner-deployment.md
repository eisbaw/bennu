---
id: TASK-0121
title: 'WireGuard inside the guest: failover with a tunnel up (owner deployment)'
status: To Do
assignee: []
created_date: '2026-12-14T13:06:03Z'
labels:
  - poc
  - wave-5
dependencies: []
ordinal: 120000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner will likely run WireGuard inside the protected guest. From the host every frame is encrypted UDP. Expected to work by construction: output commit means a peer only ever saw counters from committed epochs, so the promoted guest (restored at the committed epoch) never reuses a counter a peer has seen; journaled peer frames replay into a guest that has not consumed them. What could break: the WireGuard replay window or handshake state if any uncommitted frame escaped (it must not); rekey/keepalive timers across the restore; MTU/fragmentation through filter-bennu and the journal; the inner TCP's recovery after tail drops (TASK-0061). Also: every encrypted frame is held output, so keepalives (25 s default) trigger cuts like any output.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Journey: client <-> guest over a WireGuard tunnel (wireguard-tools in the guest image, a peer in the client netns); txn traffic through the tunnel; kill the primary; the tunnel keeps working after promotion without a new handshake being required by a replay rejection, and the checker/oracle PASS
- [ ] #2 Planted: release one uncommitted epoch's frame early; the peer later sees a reused counter (or the checker names the early frame), shown red then green
- [ ] #3 kill -> next reply through the tunnel measured vs plain pocj (~3 runs)
<!-- AC:END -->
