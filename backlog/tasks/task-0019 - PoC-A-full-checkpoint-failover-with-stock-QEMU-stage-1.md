---
id: TASK-0019
title: 'PoC-A: full-checkpoint failover with stock QEMU (stage 1)'
status: To Do
assignee: []
created_date: '2026-12-12T22:53:16Z'
updated_date: '2026-12-13T06:41:09Z'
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

forward-carried from TASK-0018: (1) Seams that exist now: qemu::Start {Boot, Incoming} ('-incoming defer'); Rig::start_incoming (returns once QMP answers, never waits for the ready line); Rig::qmp(node, json) -> the raw {"return": ...} line, connection per VM, transcript in vm-<node>/qmp.log; qmp::field/field_u64 read scalars (a key occurring twice is an error, no JSON library). QEMU runs with cwd = vm-<node>/, so console.log and qmp.sock are relative: the source and target argv are byte-identical except '-incoming defer' (pure test plus a runtime check in scenarios::migration), and sun_path cannot overflow. (2) Template: scenarios::migration plus the shared journey helpers journey_setup / journey_manifest / spawn_journey_client / wait_kill_ack / query_node / judge_journey. Order after the kill: 'promoted' (rig log v2 forbids it before the kill), client wait, query, stop_captures, log_capture_evidence for [primary, standby], judge with gaps(.., query=true). (3) Announce: a stock QEMU target announces (announce-self RARPs plus the virtio GUEST_ANNOUNCE gratuitous ARP; parameters announce-* on the target) when an incoming migration finishes loading, in process_incoming_migration_bh, *even if it stays paused* (no autostart / -S; code reading, v11.1.4 migration/migration.c). So a PoC-A standby that loads checkpoints while paused would send RARPs on every load and pull the switch away from the live primary: set announce-rounds 0 on the standby and send QMP 'announce-self' at promotion. Without that announce nothing relearns the switch: the client now ACKs every reply at once (TCP_QUICKACK), so the guest has no TCP retransmit to send, and migration-no-announce shows that ends in FAIL reply-timeout + query-failed. capture::takeover gives the RARP/ARP counts before the first reply; record them. (4) Captures use -s 256 -B 8192: a full-size capture of a ~1 Gbit/s migration stream on primary-repl dropped frames (the selftest fails on any drop). A checkpoint stream will be the same. (5) Baseline (stock migration, 128 MiB RAM-only guest, default parameters: max-bandwidth 128 MiB/s, downtime-limit 300 ms, 21 runs, host load average up to ~65): QEMU downtime 4-60 ms (mostly 4-12), total 133-227 ms, about 22.4 MB transferred of 134.75 MB RAM (zero pages skipped), QEMU-reported mbps about 1100-1360 (max-bandwidth throttles: raising it is the first knob for shorter totals), failover latency 0.3-177 ms (up to one client TCP RTO when the TXN in flight fell into the downtime). Per run: the 'migration' artifact in the run directory.

CORRECTION from TASK-0018 architect review (orchestrator): the forwarded note 'without announce nothing relearns the switch because the client QUICKACKs every reply' holds for live migration only. A promoted checkpoint always contains the released-but-unACKed last reply (output commit), so the promoted guest retransmits it and that retransmit relearns the switch, likely masking a missing announce (cf. hyp H-b87cb530). A PoC no-announce plant needs its own expected verdict measured from evidence. announce-rounds=0 + explicit announce-self at promotion matters for TASK-0024's resident standby, not TASK-0019 (which loads only at promotion). Also: supervisor should be a separate process with its own QMP monitor (Rig::qmp holds the monitor; Rig is single-threaded); ship checkpoints over the replication link, not the shared FS; switch QMP JSON to serde_json rather than growing qmp::field; client failure-to-next-reply comes in client RTO steps (~+200/+600/+1400 ms).
<!-- SECTION:NOTES:END -->
