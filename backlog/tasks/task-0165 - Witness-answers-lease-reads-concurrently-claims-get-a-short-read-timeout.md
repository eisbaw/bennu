---
id: TASK-0165
title: Witness answers lease reads concurrently; claims get a short read timeout
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T19:46:27Z'
updated_date: '2026-12-15T22:04:04Z'
labels:
  - availability
dependencies: []
priority: medium
ordinal: 162000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED fragile-code review of c360bd3 (2026-12-15), read from code; costs are estimates. The witness accept loop is serial with a 1 s read timeout: one silent connection delays the next claim by up to 1 s against a 50 ms detection budget, and lease polls queue behind a 2 s fence wait.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 A silent client connection held open during a failover does not delay kill -> promoted beyond a stated bound (journey, ~3 runs)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Witness: one thread per connection, request read timeout 250 ms (was 1 s, serial); claims serialized by their own mutex, the lease in a mutex held only to read or replace it, so a lease read never waits behind a claim's 2 s fence. Journey witness-silent-client (nodefault.rs; node agents, a bash /dev/tcp connection from the standby's namespace opened just before the kill, never written): stated bound kill -> promoted <= 500 ms. Green 3/3: 337, 108, 66 ms, PASS (the 337: fence agent took 148 ms and a 60 ms QEMU stall at the last heartbeat, host load ~100 with an e2e alongside; the claim was served while the silent connection was still open). Red (old serial witness): 1069, 1034 ms. Recipe just witness-silent. Limit: no cap on connection threads (a connection flood spawns threads; each lives at most 250 ms if silent).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
The witness serves each connection on its own thread with a 250 ms request timeout; lease reads never wait for a claim. witness-silent-client: 66-337 ms vs 1034-1069 ms before.
<!-- SECTION:FINAL_SUMMARY:END -->
