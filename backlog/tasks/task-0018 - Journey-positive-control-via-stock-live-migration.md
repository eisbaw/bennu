---
id: TASK-0018
title: 'Journey: positive control via stock live migration'
status: To Do
assignee: []
created_date: '2026-12-12T22:42:20Z'
updated_date: '2026-12-13T05:31:49Z'
labels:
  - journey
  - wave-1
dependencies:
  - TASK-0008
ordinal: 18000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TESTING.md 'Prove the check bites': the rig must be shown capable of a PASS before any project code exists, otherwise the first failover failure is undiagnosable (rig or system?). While the client runs, live-migrate the guest with stock QEMU from the primary to the standby namespace, then stop the primary. Proves network takeover through the switch, same-connection detection and the checker's PASS path.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 just e2e runs the scenario and asserts verdict PASS on the same connection with all acknowledged IDs present in the standby guest (via the ID query)
- [ ] #2 Switch capture shows replies after migration coming from the standby uplink
- [ ] #3 Failure to relearn the MAC (announce-self disabled) is shown to produce FAIL, not PASS
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0006: the checker requires every manifest link of the primary to end the rig log down (else INVALID kill-incomplete). The AC3 idea of keeping the primary uplink up (announce test) conflicts: list only the links the scenario takes down in the manifest, or propose a format v2 (acceptance/ commit). PASS also needs 'first-reply-after-kill <promoted>' from the switch capture and 'emitted-after-kill <primary> 0'.

forward-carried from TASK-0005: rig cuts are tc drops on the switch-side port, not link-down, so the bridge keeps the primary's learned MAC: the PoC comment's 'keep the uplink up' worry is moot, and a missing announce does show (the move scenario proves an unannounced guest is unreachable while the switch still points at primary-up). Kill = Rig::kill_node (cuts, then SIGKILL). Captures sit in front of the cut; first-reply-after-kill and emitted-after-kill come from Rig::log_capture_evidence.

forward-carried from TASK-0006 (formats v2): rig.log v2 and query v2 (acceptance/FORMATS.md). The checker now needs: 'kill <primary> after-ack <seq>' with that ack in the client log at or before the kill; 'dead <primary>'; links cut before the kill; the query run after the client's end (its start stamp must be later than the end and the kill); 'emitted-after-kill' for EVERY manifest node, written after the query's done; a non-promoted standby emitting is FAIL unpromoted-node-emitted. Rig log lines are stamped when written; a captured frame's time goes in the first-reply-after-kill field. An ack at exactly the kill instant counts as before the kill.

forward-carried from TASK-0004: needed before migration: (1) guest VMs have no QMP yet; add -qmp unix:<vm-dir>/qmp.sock,server=on,wait=off in qemu::guest_args (opt_path refuses commas; mind the 108-byte sun_path limit with deep target/ paths). (2) Rig::boot_vm only does a fresh boot and waits for the guest's console ready line, which an -incoming target never prints; split it into start (Boot | Incoming(uri)) and wait-ready. (3) Primary and standby argv must be identical except console path, QMP path and -incoming; add a pure test. The guest IP and MAC come from the kernel command line and QEMU's -device mac=, and boot parameters only take effect on a fresh boot (a migration target runs the source's RAM). (4) The persistent tap 'guest' outlives QEMU: a second VM on the same node needs the tap reused or deleted in reap_guest, and a per-instance vm dir.

forward-carried from TASK-0008: (1) Template: scenarios::unprotected (schedule, params, manifest, client, ack-trigger loop, kill, stop_captures, log_capture_evidence, then 'remus-harness check --run <out>' and journey_mismatch against a line in acceptance/journey.expected; a 'migration PASS' line parses: PASS with no codes). Add the new scenario name to scenarios::NAMES and to selftest::replay_journeys' list. (2) Order for a PASS run: client ends, then 'remus-harness query --node <promoted> --out <out>/query', then stop_captures + log_capture_evidence (capture lines must be stamped after the query's done). judge_run includes 'query' iff the file exists. Log 'promoted <standby>'. (3) Seam in rig.rs: boot_vm = start_vm + wait_listening (add_tap separate). An -incoming target is a second start mode in start_vm (qemu::guest_args gets -incoming and -qmp unix:<vm-dir>/qmp.sock; mind sun_path 108 bytes) and must not call wait_listening (a target never prints the ready line). vm_dir(node) and qemu::TAP are per node: a second VM on one node needs its own dir and the tap reused, and two VMs at once on a node would clash on the tap name. (4) artifacts::gaps does not require 'query'; add it for PASS runs. (5) Schedule now leaves 100..130 transactions after the kill ack (about 1 s at 10 ms) so a slow kill still lands while the client sends (QA saw 0.57 s trigger latency under load; TASK-0037). In a PASS run all of them go to the standby, so the run takes about 1 s more. (6) params records remus-commit and the qemu file the binary's sha256.
<!-- SECTION:NOTES:END -->

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:26Z

---

PoC review, unverified: AC 3 may not bite as written. If stopping the primary takes its switch port down, the bridge is expected to flush that port's learned MAC and flood the client's next frame, which reaches the standby without any announce, giving PASS. To make the fixture fail for the right reason keep the primary's uplink up (guest gone, port alive) with announce-rounds=0. Same effect in failover runs: kill = SIGKILL + link-down may hide a missing announce on the local rig, so PoCs record from the switch capture whether an announce was seen before the first reply.

---
<!-- COMMENTS:END -->
