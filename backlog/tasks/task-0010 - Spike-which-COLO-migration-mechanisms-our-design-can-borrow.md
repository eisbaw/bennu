---
id: TASK-0010
title: 'Spike: which COLO/migration mechanisms our design can borrow'
status: Done
assignee: []
created_date: '2026-12-12T22:35:28Z'
updated_date: '2026-12-13T12:39:29Z'
labels:
  - research
  - wave-1
  - parked
dependencies:
  - TASK-0002
  - TASK-0003
  - TASK-0004
  - TASK-0009
ordinal: 10000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Milestone 0. The project follows the PRD design; COLO is not adopted (PRD Non-goals, Decision 9). docs/prior-art.md found from code reading that COLO cannot keep the secondary paused (unconditional vm_start()). Hypothesis (in hyp, with falsification criterion committed before evidence): COLO's receiver staging (colo_cache + buffered device blob, reset -> flush RAM -> load devices) can be driven to load checkpoints into a QEMU whose vCPUs never run until promotion, with a small patch to our fork (stated diffstat bound). Also check experimentally the cut order (device save before final dirty sync). Local machine, flake QEMU, RAM-only guest. Timebox: 2 days; if exceeded, assess with what exists and stop.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 hyp hypothesis, criterion and bounds committed before any evidence commit; assessed with linked evidence at the end
- [ ] #2 Evidence that the standby's vCPUs never ran before promotion while it received at least N checkpoints
- [ ] #3 Patch diffstat recorded as evidence; PRD open decision 1 updated with which mechanisms to borrow and why
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0003: QEMU is pinned: v11.1.4 on local branch remus, machine pc-q35-11.1, -cpu IvyBridge-v2 (use ',enforce'), -accel kvm. Use $QEMU_BIN (default build/qemu/qemu-system-x86_64 from 'just qemu-build'; parity: 'just qemu-nix' then QEMU_BIN=result-qemu/bin/qemu-system-x86_64). 'nix build .#qemu' builds the qemu commit recorded in HEAD unless something outside qemu/ is dirty (PRD pitfall), so test uncommitted QEMU edits with qemu-build only. Build has KVM+TCG, slirp, replication, colo-proxy; no audio/GUI/docs/vhost/tools (qemu-img absent). Record 'just qemu-describe' in run artifacts.

Orchestrator 2026-12-13: parked together with TASK-0021 (PoC-B not built; PoC-C done without COLO code).

forward-carried from TASK-0013: PRD open decision 1 (which QEMU pieces to reuse) is closed as PRD decision 13: migration's dirty sync and COLO's cut order, borrowed into x-remus-cut; COLO's receiver not used (decision 12, PoC-B not needed). Open decision 1 is now the output gate implementation; fencing stays open decision 2.
<!-- SECTION:NOTES:END -->

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:25Z

---

PoC review, checked against the submodule (v11.1.4), not only v11.2.0-rc4: migration/colo.c has the cut order (device state to buffer, then qemu_savevm_query_pending_final, then RAM), colo_cache staging and vmstate_loading; the secondary calls vm_start() in two places (start of colo_process_incoming_thread, end of colo_incoming_process_checkpoint); tests/qtest/migration/colo-tests.c exists. x-checkpoint-delay defaults to 20 s; colo_checkpoint_delay_set() notifies a checkpoint when the parameter is set while in COLO state, a possible on-demand trigger without a patch (untested). COLO failover does not call qemu_announce_self(). This spike is single-host and needs no rig; PoC-B (TASK-0021) only puts its patch on the rig.

---
<!-- COMMENTS:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Closed without a spike: PRD decision 13 settles what is borrowed from QEMU (migration's dirty sync, COLO's cut order, not COLO's code). PoC-B is not needed.
<!-- SECTION:FINAL_SUMMARY:END -->
