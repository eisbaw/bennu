---
id: TASK-0019
title: 'PoC-A: full-checkpoint failover with stock QEMU (stage 1)'
status: To Do
assignee: []
created_date: '2026-12-12T22:53:16Z'
updated_date: '2026-12-13T05:31:49Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0008
  - TASK-0018
  - TASK-0023
ordinal: 19000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Smallest end-to-end failover: PRD stage 1 with no QEMU patches, to prove gate + takeover + checker together. Rust supervisor on the rig. Cut: QMP stop -> plug block (TASK-0023 gate) -> migrate the whole machine to file:<tmp> -> wait for completed -> cont -> ship the file to the standby side, which renames it into place when whole and ACKs -> release that epoch. One epoch in flight; periodic cut, skipped while the previous one is unACKed. Promotion after the kill: start QEMU with -incoming from the last whole file on the standby node, then cont. No resident standby and no deltas here: those are PoC-A2 (TASK-0024). Facts from the QEMU source (v11.1.4): after a completed migrate the VM is in postmigrate and a second migrate is refused until cont (migration.c), so the order stop, migrate, cont is fixed; max-bandwidth defaults to unlimited; kvmclock is saved at stop and written back at cont (hw/i386/kvm/clock.c), so guest time loses every pause and pauses must be timed from outside the guest; QEMU announces itself after an incoming migration (process_incoming_migration_bh). Expect and record, not fix: packets held longer than the client's TCP retransmit timeout cause retransmits; after failover the next reply waits for a TCP retransmit (client's or guest's), so failure-to-next-reply comes in retransmit-timer steps. Checker timeouts must allow for that. The former spike dependency TASK-0016 is dropped: this PoC measures its own pause and size. Timebox: 2 days.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker PASS on the local rig for a kill after K acks, over repeated seeded runs (count recorded); gate oracle (TASK-0023) clean on those runs
- [ ] #2 Planted 'release epoch before the standby stored it', with the kill event-triggered between that release and the store, yields FAIL naming the lost ID
- [ ] #3 Externally timed pause per cut, checkpoint size, packet hold time and failure-to-next-reply (split: promote command, QEMU start + load, first guest packet, next reply) recorded with raw data
- [ ] #4 Known shortcuts and limits listed in task notes; tentative findings in hyp; confirmed follow-ups filed as tasks
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0006 (formats v2): rig.log v2 and query v2 (acceptance/FORMATS.md). The checker now needs: 'kill <primary> after-ack <seq>' with that ack in the client log at or before the kill; 'dead <primary>'; links cut before the kill; the query run after the client's end (its start stamp must be later than the end and the kill); 'emitted-after-kill' for EVERY manifest node, written after the query's done; a non-promoted standby emitting is FAIL unpromoted-node-emitted. Rig log lines are stamped when written; a captured frame's time goes in the first-reply-after-kill field. An ack at exactly the kill instant counts as before the kill.

forward-carried from TASK-0004: the guest is RAM only, 128 MiB (qemu::RAM_MIB), kernel 6.18 tinyconfig with CONFIG_KVM_GUEST (kvmclock), so guest-side time hides pauses; time pauses from the host. Boot to listening takes about 0.3-0.5 s here, so 'start a fresh standby' is cheap compared with a migration. The planted-bug knob remus_forget_seq is a boot parameter: it cannot be planted on a migration target. Use the TESTING 'reply before ACK' planted bug in the supervisor, not the guest. The serial console goes to a file: an output path outside the gate, harmless only because the checker never reads it.

forward-carried from TASK-0008: reuse scenarios::unprotected's shape and 'remus-harness check --run DIR' (one judge for rig and 'just replay'); expectations as lines in acceptance/journey.expected (acceptance-only commit first, then code, merged --no-ff). Replay only re-judges the evidence files, not the pcaps (TASK-0036); kill latency and the kill-stamp meaning are open (TASK-0037): with a periodic cut, the post-kill margin of 100..130 transactions is what keeps the kill inside client activity. The planted 'release before standby stored it' run can follow unprotected-noop-kill's pattern: a permanent planted scenario with its own expected line, not a manual mutation. Promotion = start QEMU -incoming on the standby node: needs the start_vm seam described in TASK-0018's notes.
<!-- SECTION:NOTES:END -->
