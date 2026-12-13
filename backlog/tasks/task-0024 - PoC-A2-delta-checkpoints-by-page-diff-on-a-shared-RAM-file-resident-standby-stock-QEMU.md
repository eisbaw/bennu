---
id: TASK-0024
title: >-
  PoC-A2: delta checkpoints by page diff on a shared RAM file, resident standby
  (stock QEMU)
status: To Do
assignee: []
created_date: '2026-12-12T23:42:14Z'
updated_date: '2026-12-13T09:22:56Z'
labels:
  - poc
  - wave-1
dependencies:
  - TASK-0019
  - TASK-0007
ordinal: 24000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Tests the PRD core principle (remember what changed, read its value at the cut; local squash) and a resident standby with no QEMU patches. Both QEMUs keep guest RAM in a memory-backend-file (share=on) and set x-ignore-shared. Cut on the primary: stop -> plug block -> migrate device state to a file (RAM is skipped) -> supervisor compares the RAM file with its shadow of the last ACKed generation and copies every differing page plus the device blob into one sealed batch (parent id, lengths, checksum) -> cont -> send. Writes between cuts are never recorded; a page written twice appears once with its final value. Standby: QEMU already running with -incoming defer and vCPUs never run; the agent stages the whole batch, checks the parent, then applies pages to the standby RAM file and keeps the device blob, then ACKs; the primary releases the epoch on ACK. Apply is an idempotent redo of a complete batch, so a dead primary cannot leave a mix. Promotion: finish any redo, migrate-incoming the kept device blob (the one shot QEMU allows), cont. The full compare makes the pause O(RAM); that is the cost the fork's dirty tracking removes in PoC-C, and the compare stays as ground truth for it. Checked on stock QEMU 10.2 with a firmware-only guest (hyp): device-only checkpoint is repeatable (stop, migrate, cont), about half a MiB and tens of ms; a second migrate without cont is refused; the standby leaves its RAM file byte-identical through init and load; a second migrate-incoming is refused. Not yet checked: the same with -kernel and virtio-net attached to a tap, on our QEMU version. Timebox: 2 days.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Acceptance checker PASS over repeated seeded runs (count recorded) for a kill after K acks; the promoted QEMU process was started before the kill
- [ ] #2 Planted 'release before the standby applied the batch', with the kill event-triggered inside that window, yields FAIL naming the lost ID
- [ ] #3 Planted 'drop one changed page from a batch' is reported by the full-state oracle with the guest address (standby RAM file vs primary RAM file at the same cut)
- [ ] #4 Squash shown: a guest write sequence P=A, Q=X, P=B between two cuts gives a batch holding P and Q once with final values; bytes per checkpoint recorded next to PoC-A's
- [ ] #5 Primary killed mid-transfer of a batch: the standby promotes the previous generation and the checker still returns PASS
- [ ] #6 Pause split (device save, compare, copy) and promote-to-first-reply split recorded; unverified items above assessed in hyp
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0018: (1) A stock target announces when an incoming load finishes, even while paused (migration.c process_incoming_migration_bh, code reading), so a resident standby must run with announce-rounds 0 and get QMP 'announce-self' at promotion. The journey bites on a missing announce now (migration-no-announce: FAIL reply-timeout query-failed), because the client ACKs every reply at once (TCP_QUICKACK) and the guest has no retransmit to relearn the switch with. With delayed ACKs the guest's own retransmit relearned the MAC about 205 ms after resume and masked it (hyp H-b87cb530). (2) Baseline to beat, stock migration of the 128 MiB guest: about 22.4 MB per full transfer, QEMU downtime 4-60 ms (mostly 4-12), total 133-227 ms (see the 'migration' artifact). A page-diff delta should be far below 22 MB per cut; zero pages are already skipped by stock migration. (3) Rig::qmp / qmp::field are the QMP seam; QEMU cwd is the vm dir (relative qmp.sock, console.log). Captures are snaplen 256 with an 8 MiB buffer, so a fast replication stream does not drop frames.

CORRECTION from TASK-0018 architect review (orchestrator): the forwarded note 'without announce nothing relearns the switch because the client QUICKACKs every reply' holds for live migration only. A promoted checkpoint always contains the released-but-unACKed last reply (output commit), so the promoted guest retransmits it and that retransmit relearns the switch, likely masking a missing announce (cf. hyp H-b87cb530). A PoC no-announce plant needs its own expected verdict measured from evidence. announce-rounds=0 + explicit announce-self at promotion matters for TASK-0024's resident standby, not TASK-0019 (which loads only at promotion). Also: supervisor should be a separate process with its own QMP monitor (Rig::qmp holds the monitor; Rig is single-threaded); ship checkpoints over the replication link, not the shared FS; switch QMP JSON to serde_json rather than growing qmp::field; client failure-to-next-reply comes in client RTO steps (~+200/+600/+1400 ms).

forward-carried from TASK-0023: reuse the output gate as in TASK-0019's note (Rig::gate_* in crates/remus-rig/src/rig.rs, oracle remus-harness gate-check). Delta cuts shorten the epoch but the gate cost is fixed per epoch: block ~4.5 ms + release with drop check ~8.8 ms (nsenter+tc spawns), so with short epochs the driver dominates; hyp H-4ab51b6f (persistent netlink socket or tc -batch, < 1 ms) is the lever if hold time matters. Node bridges are now built with mcast_snooping 0 (otherwise br0 emits IGMP through the gate).

forward-carried from TASK-0018 (rework): promotion = cont + QMP announce-self after the kill; a resident standby must keep announce-rounds 0 while it loads (QEMU announces at load end even when paused). The planted 'promotion without announce' is deterministic only with a quiet guest (client hold) and a query inside the guest's 5 s ARP-probe window; under real traffic a guest's pending reply or retransmit relearns the switch by itself.

COMPASS: run the resident-standby feasibility probe (-kernel + virtio-net tap, -incoming on v11.1.4, repeated loads while paused) first; result goes in hyp.

Feasibility probe (orchestrator side probe, 2026-12-13, QEMU 11.1.4, scratch evidence in session scratchpad a2probe/runs): RESULT: mechanism (b) is the A2 design: resident standby '-S -incoming defer' + memory-backend-file share=on (/dev/shm) + announce-rounds=0; our own page writer keeps the standby RAM file current; at promotion QEMU loads ONLY the device-state stream (x-ignore-shared on, primary RAM also on a shared memory-backend-file), then announce-self + cont. Facts: (1) migrate-incoming is ONE-SHOT per process (error 'The incoming migration has already been started'; static once in migration.c) so the standby can load only once, at promotion. (2) Device-only stream with x-ignore-shared: ~327 KB (about 200 KB is non-shared ROM/BIOS RAM), stop->completed 18-57 ms. Full stream is 22.1 MB. (3) Promotion (b): migrate-incoming+announce-self+cont 10-95 ms; restart-QEMU option (a) 91-173 ms (~100 ms is QEMU machine init). First reply after (b) 12-137 ms (once 231, unexplained; hypothesis: announce vs stale bridge entry). (4) Correctness smoke: 3 page-diff cuts then promotion -> ids-match 20/20; 30 more txns OK. (5) Device-only LOAD writes one guest page (0x198a000, likely kvmclock): the RAM oracle must compare the standby file before load or mask that page. (6) cont on the source is refused until runstate is postmigrate (0.8-4.8 ms after 'completed'): poll query-status. (7) Paused target's announce is queued until cont; announce-rounds=0 suppresses; guest's own ARP after cont relearns the bridge (masks a missing announce). Delta per cut at 20 txns: ~105 dirty pages (~430 KB) + 327 KB blob; pause 151-178 ms dominated by a Python 128 MiB compare: the real page writer must use KVM dirty log (QEMU dirty bitmap) or a fast native compare, measure.

forward-carried from TASK-0019 (PoC-A measured, 30 runs, loaded host): pause p50 72 ms of which QEMU's whole-RAM save is 60 ms (84%); 22 MB per cut; failover p50 1.58 s of which spawning the standby QEMU is 0.93 s and the client's next TCP retransmit 0.6 s; load of the file only 43 ms. What to change first: (1) resident pre-started standby (your design) removes the 0.93 s QEMU start outright; (2) RAM diff instead of the whole-machine save attacks the 60 ms pause, but the full compare is O(RAM) too: measure compare time per 128 MiB early, since the save already includes QEMU's zero-page scan; (3) the next-reply cost comes from the gate hold inflating the client RTO (~0.86 s, see hyp H-8f2a11f4): shorter cut-to-release (ship ~90 ms of 22 MB now) lowers the hold and thus the RTO; a small delta ships far faster. Reusable now: remus-rig supervise/receive skeleton, gate_io::Gate::attach (gate handed over by the rig), checkpoint::next_tick and EpochRecord, poc.rs promote() and the contiguous failover split (split-* adds up to failover-ms), poc_report. Gotchas: cont right after 'completed' is refused until runstate is postmigrate; set max-bandwidth (default 128 MiB/s throttles even a stopped save); the kill must be on exactly ack K, so planted windows need the client hold after K-1 (poc-early-release pattern); read plant evidence from gate.log, not process stdout; replication segment is MTU 9000 now (capture drops otherwise). Your AC5 (kill mid-transfer) is already exercised by chance in PoC-A when the kill lands mid-ship; make it deterministic there.
<!-- SECTION:NOTES:END -->
