---
id: TASK-0008
title: 'Journey: unprotected failover through the full rig'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-13T04:50:50Z'
labels:
  - journey
  - wave-1
dependencies:
  - TASK-0004
  - TASK-0005
  - TASK-0006
ordinal: 8000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Negative control through the whole rig before any checkpoint code exists. Boot the guest in the primary namespace, run the client, kill the primary after K acks with no standby. Wired into just e2e as a fixture asserting FAIL with reason 'no promoted node'. Also establishes failure artifacts (TESTING.md 'Failure artifacts') and the replay recipe. Friction found is filed: tasks if confirmed, hyp if tentative.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just e2e runs the scenario and asserts verdict FAIL with reason 'no promoted node' after at least K acks (not INVALID, not a crash)
- [ ] #2 Each run writes one artifact directory with every field TESTING.md lists
- [ ] #3 Replaying from the artifact directory alone reproduces the same verdict and reason
- [ ] #4 Friction found during the walk is filed (tasks or hyp entries)
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: e2e currently is 'e2e: lint test' with no body; the rig journey goes in its body. The 10-minute budget comment in the Justfile is not enforced yet.

forward-carried from TASK-0006: unprotected run gives FAIL with reasons 'reply-timeout' (client ends timeout; its --reply-timeout-ms bounds the run) and 'no-promoted-node'; see acceptance/fixtures/unprotected-no-promoted-node for the exact evidence shape (no standby lines in manifest, no promoted event, no query file). Replay = 'remus-harness check' on the artifact dir's files; exit 0/1/2 = PASS/FAIL/INVALID. failover-latency-ns includes up to one client interval of idle time.

forward-carried from TASK-0005: the 'rehearsal' scenario in crates/remus-rig/src/scenarios.rs is this journey with a plain endpoint instead of QEMU (schedule, manifest, client, ack-triggered faults and kill, captures, Rig::log_capture_evidence, remus-harness check -> FAIL reply-timeout + no-promoted-node); swap Rig::place_guest's veth+serve for QEMU's tap and reuse the rest. With real QEMU remove the detach_guest call in Rig::kill_node (it exists only because the stand-in's kernel TCP stack outlives its process). Artifacts already land in one --out dir (commands.log, capture/*.pcap, capture/summary, schedule, manifest, rig.log, client.log, verdict); QEMU identity, guest image hash and kernel version are still missing. Rig::append refuses decreasing stamps, so first-reply-after-kill (frame time) can abort a run: TASK-0028.

forward-carried from TASK-0006 (formats v2): rig.log v2 and query v2 (acceptance/FORMATS.md). The checker now needs: 'kill <primary> after-ack <seq>' with that ack in the client log at or before the kill; 'dead <primary>'; links cut before the kill; the query run after the client's end (its start stamp must be later than the end and the kill); 'emitted-after-kill' for EVERY manifest node, written after the query's done; a non-promoted standby emitting is FAIL unpromoted-node-emitted. Rig log lines are stamped when written; a captured frame's time goes in the first-reply-after-kill field. An ack at exactly the kill instant counts as before the kill.

forward-carried from TASK-0004: boot the guest with Rig::boot_vm(node, ip, mac, None) (QEMU_BIN and REMUS_GUEST come from the Justfile; e2e accepts only the defaults). Rig::kill_node works for VMs: it cuts the links, skips the stand-in detach (the persistent tap stays, so anything QEMU sent before dying still counts in emitted-after-kill), then SIGKILLs and reaps QEMU. Rig::announce refuses VMs (QEMU announce-self needs QMP, not wired yet). A node cannot boot a second VM yet: vm-<node>/ and the persistent tap 'guest' already exist (see TASK-0018 note). The run dir already holds the failure-artifact pieces: vm-<node>/qemu.cmdline (replayable, resolved binary), console.log, qemu.stderr, and the qemu and guest identity files (hashes checked against the booted files). The guest scenario's transactions() is the client + query + ids pattern to reuse.
<!-- SECTION:NOTES:END -->
