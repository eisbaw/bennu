---
id: TASK-0019
title: 'PoC-A: full-checkpoint failover with stock QEMU (stage 1)'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:53:16Z'
updated_date: '2026-12-13T09:22:45Z'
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
- [x] #1 Acceptance checker PASS on the local rig for a kill after K acks, over repeated seeded runs (count recorded); gate oracle (TASK-0023) clean on those runs
- [x] #2 Planted 'release epoch before the standby stored it', with the kill event-triggered between that release and the store, yields FAIL naming the lost ID
- [x] #3 Externally timed pause per cut, checkpoint size, packet hold time and failure-to-next-reply (split: promote command, QEMU start + load, first guest packet, next reply) recorded with raw data
- [x] #4 Known shortcuts and limits listed in task notes; tentative findings in hyp; confirmed follow-ups filed as tasks
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Supervisor process (remus-rig supervise) in the primary netns with its own QMP socket: per epoch stop, block, migrate file:, cont, ship over repl TCP, wait ACK, release; periodic, skip while busy; per-epoch raw metrics file.
2. Receiver process (remus-rig receive) in the standby netns: stage, fsync, rename, fsync dir, ACK; log per store.
3. Gate driver shared by Rig and supervisor (one Gate struct, tc runner prefix).
4. Scenario poc: boot primary, gate, receiver, supervisor, client; kill on ack K (links, QEMU, supervisor); promote = start -S -incoming defer on standby, migrate-incoming file:last, wait paused, cont, promoted, announce-self. Gate oracle + journey checker. Metrics artifact.
5. Scenario poc-early-release: supervisor frozen from ack K: releases epoch before shipping, never ships; kill on first ack after that release. Acceptance expectations first (--no-ff branch).
6. Soak recipe; measurements; notes to 0024/0020.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0006 (formats v2): rig.log v2 and query v2 (acceptance/FORMATS.md). The checker now needs: 'kill <primary> after-ack <seq>' with that ack in the client log at or before the kill; 'dead <primary>'; links cut before the kill; the query run after the client's end (its start stamp must be later than the end and the kill); 'emitted-after-kill' for EVERY manifest node, written after the query's done; a non-promoted standby emitting is FAIL unpromoted-node-emitted. Rig log lines are stamped when written; a captured frame's time goes in the first-reply-after-kill field. An ack at exactly the kill instant counts as before the kill.

forward-carried from TASK-0004: the guest is RAM only, 128 MiB (qemu::RAM_MIB), kernel 6.18 tinyconfig with CONFIG_KVM_GUEST (kvmclock), so guest-side time hides pauses; time pauses from the host. Boot to listening takes about 0.3-0.5 s here, so 'start a fresh standby' is cheap compared with a migration. The planted-bug knob remus_forget_seq is a boot parameter: it cannot be planted on a migration target. Use the TESTING 'reply before ACK' planted bug in the supervisor, not the guest. The serial console goes to a file: an output path outside the gate, harmless only because the checker never reads it.

forward-carried from TASK-0008: reuse scenarios::unprotected's shape and 'remus-harness check --run DIR' (one judge for rig and 'just replay'); expectations as lines in acceptance/journey.expected (acceptance-only commit first, then code, merged --no-ff). Replay only re-judges the evidence files, not the pcaps (TASK-0036); kill latency and the kill-stamp meaning are open (TASK-0037): with a periodic cut, the post-kill margin of 100..130 transactions is what keeps the kill inside client activity. The planted 'release before standby stored it' run can follow unprotected-noop-kill's pattern: a permanent planted scenario with its own expected line, not a manual mutation. Promotion = start QEMU -incoming on the standby node: needs the start_vm seam described in TASK-0018's notes.

forward-carried from TASK-0018: (1) Seams that exist now: qemu::Start {Boot, Incoming} ('-incoming defer'); Rig::start_incoming (returns once QMP answers, never waits for the ready line); Rig::qmp(node, json) -> the raw {"return": ...} line, connection per VM, transcript in vm-<node>/qmp.log; qmp::field/field_u64 read scalars (a key occurring twice is an error, no JSON library). QEMU runs with cwd = vm-<node>/, so console.log and qmp.sock are relative: the source and target argv are byte-identical except '-incoming defer' (pure test plus a runtime check in scenarios::migration), and sun_path cannot overflow. (2) Template: scenarios::migration plus the shared journey helpers journey_setup / journey_manifest / spawn_journey_client / wait_kill_ack / query_node / judge_journey. Order after the kill: 'promoted' (rig log v2 forbids it before the kill), client wait, query, stop_captures, log_capture_evidence for [primary, standby], judge with gaps(.., query=true). (3) Announce: a stock QEMU target announces (announce-self RARPs plus the virtio GUEST_ANNOUNCE gratuitous ARP; parameters announce-* on the target) when an incoming migration finishes loading, in process_incoming_migration_bh, *even if it stays paused* (no autostart / -S; code reading, v11.1.4 migration/migration.c). So a PoC-A standby that loads checkpoints while paused would send RARPs on every load and pull the switch away from the live primary: set announce-rounds 0 on the standby and send QMP 'announce-self' at promotion. Without that announce nothing relearns the switch: the client now ACKs every reply at once (TCP_QUICKACK), so the guest has no TCP retransmit to send, and migration-no-announce shows that ends in FAIL reply-timeout + query-failed. capture::takeover gives the RARP/ARP counts before the first reply; record them. (4) Captures use -s 256 -B 8192: a full-size capture of a ~1 Gbit/s migration stream on primary-repl dropped frames (the selftest fails on any drop). A checkpoint stream will be the same. (5) Baseline (stock migration, 128 MiB RAM-only guest, default parameters: max-bandwidth 128 MiB/s, downtime-limit 300 ms, 21 runs, host load average up to ~65): QEMU downtime 4-60 ms (mostly 4-12), total 133-227 ms, about 22.4 MB transferred of 134.75 MB RAM (zero pages skipped), QEMU-reported mbps about 1100-1360 (max-bandwidth throttles: raising it is the first knob for shorter totals), failover latency 0.3-177 ms (up to one client TCP RTO when the TXN in flight fell into the downtime). Per run: the 'migration' artifact in the run directory.

CORRECTION from TASK-0018 architect review (orchestrator): the forwarded note 'without announce nothing relearns the switch because the client QUICKACKs every reply' holds for live migration only. A promoted checkpoint always contains the released-but-unACKed last reply (output commit), so the promoted guest retransmits it and that retransmit relearns the switch, likely masking a missing announce (cf. hyp H-b87cb530). A PoC no-announce plant needs its own expected verdict measured from evidence. announce-rounds=0 + explicit announce-self at promotion matters for TASK-0024's resident standby, not TASK-0019 (which loads only at promotion). Also: supervisor should be a separate process with its own QMP monitor (Rig::qmp holds the monitor; Rig is single-threaded); ship checkpoints over the replication link, not the shared FS; switch QMP JSON to serde_json rather than growing qmp::field; client failure-to-next-reply comes in client RTO steps (~+200/+600/+1400 ms).

forward-carried from TASK-0023: output gate interface (crates/remus-rig, inside the rig): rig.gate_install(PRIMARY, gate::LIMIT_BYTES) once (plug starts BLOCKED: everything after install is held), then per epoch strictly in this order: e = rig.gate_filling(); QMP stop; rig.gate_mark(Mark::Stop, e); rig.gate_block() (returns e; refused while an epoch is in flight); rig.gate_mark(Mark::Cont, e) just BEFORE QMP cont; wait for the standby's commit of e; rig.gate_mark(Mark::Ack, e); rig.gate_release(e) (fails loudly if sch_plug dropped anything). No new block until the release returned (sch_plug keeps one closed-epoch count; a second block loses the boundary, measured). Block must happen while the guest is stopped (after stop, before cont), else post-cut frames ride out with epoch e. At failover/teardown rig.gate_open() (release_indefinite). Judge with: capture the tap via rig.start_node_capture(PRIMARY, "guest") AFTER boot (the tap exists only then), write frames (see gate_scenarios::to_frames) and run remus-harness gate-check --run DIR; acceptance/gate.expected style. Costs today: about 13 ms of tc spawns per epoch plus the ack; hold ~ one epoch cycle (42 ms with a 20 ms run window); a request/reply client gets about one txn per cycle. The gate owns the root qdisc of the node-side 'up': do not combine with Rig::netem on primary-up. Promote the standby with its own uplink ungated (or gate it the same way after promotion).

forward-carried from TASK-0018 (rework, supersedes the earlier composition note): the migration journey now has the PoC shape. Target '-S -incoming defer' with announce-rounds 0 (QEMU announces at load end even while paused); on ack K migrate and wait until the source is postmigrate and the target paused; kill_node; then cont, 'promoted', QMP announce-self (50/550/5/100). Copy this order: the standby must emit nothing before the kill (asserted), or ack-before-reply-frame / two-emitter races return. Every journey asserts capture::two_emitters is absent (scenarios::single_emitter); TASK-0019 relies on it. The positive control uses a 10 s client reply timeout because the rig's own steps reached 2.6 s under heavy load; PoC-A should decide its own timeout and record failover latency. The client has --hold-after-ack/--hold-file for a quiet guest at a cut. The 'migration' artifact v2 records per-step times and the service gap.

Implementation (merged 429ace5 = dcc9ab6 acceptance + 29ab2c6 code, --no-ff): supervisor.rs (remus-rig supervise, own process in the primary netns, own QMP monitor supervisor.sock, gate handed over via gate_io.rs), receiver.rs (remus-rig receive, standby netns, stage/fsync/rename/'current' symlink, ACK 'stored E'), poc.rs (journeys poc, poc-early-release), checkpoint.rs (pure: framing, next_tick, EpochRecord), poc_report.rs + just poc-soak (measurement tables). Checkpoint files live on private tmpfs mounts (primary-ram, standby-ram) in the holder's mount ns; shipped over the replication link only.

Results (host load average 55-90 throughout): poc 30/30 PASS (plus 17/17 in an earlier batch whose 3 other runs died on a rig capture drop, fixed below); poc-early-release 10/10 FAIL reply-timeout missing-id naming ID K; gate oracle PASS on poc, FAIL release-before-ack early-frame on the plant; just e2e exit 0 (21 checks, both PoC journeys + replay). Owner steer afterwards: no more soaks for PoCs.

Measurements, 30-run report (target/poc-soak/20261213T095500-2923813-poc/report, raw per-epoch data in each run's supervisor.log, frames, gate.log, poc), p50 [min..max]:
- pause (stop sent..cont returned) 71.6 [41.9..235.7] ms, n=670 cuts; of which migrate-to-postmigrate 60.2 [35.2..203.1], tc block 4.6, stop 2.4, cont 2.7 ms. QEMU's own total-time 57 ms.
- checkpoint size 22.08 [22.02..22.14] MB (128 MiB guest, zero pages skipped).
- ship after cont 90.3 [38.6..410.2] ms; standby store+ack 8.9 ms; cut to release 172 [100..466] ms; epoch cycle 200 [150..500] ms at a 50 ms period (3 ticks skipped p50).
- packet hold (tap..switch) 204 [127..464] ms, n=636 frames.
- failover kill..client next ack 1575 [874..2332] ms = kill 39 + promote cmd 0.2 + QEMU start 930 [704..1134] + load 43 [28..68] + to cont 0.001 + first guest packet 2.5 [1.3..6.3] + next reply 602 [44..1152].
What dominates: pause = QEMU's whole-RAM save (84%); failover = spawning the standby QEMU (59%) and then the client's TCP retransmit (next reply), whose RTO is ~0.86 s because the gate holds each reply one epoch cycle (seed 1 capture: retransmit at +843 ms before promotion was done, reply at the second retransmit +1804 ms). hyp H-48db9898, H-ea606f71, H-8f2a11f4 supported with linked evidence.

Gotchas: (1) cont right after query-migrate 'completed' is refused (runstate still finish-migrate); the supervisor waits for postmigrate, inside the pause. (2) QEMU's default max-bandwidth throttles even a stopped VM's save: set 1 TiB/s. (3) The checker requires the kill on exactly ack K, so the plant is armed while the client holds after ack K-1 and the supervisor reads the arm flag after stop returns; the first early release is read from gate.log (logged before tc), not from supervisor stdout, which lost a race with the kill. (4) The 1500-MTU checkpoint stream (~1 GB/run) made the primary-repl tcpdump drop frames on this host: replication segment MTU 9000 + 32 MiB capture ring. (5) Planted verdict also has reply-timeout: the restored older guest and the client disagree on TCP state; expected line measured from evidence.

Shortcuts/limits: no failure detection or fencing (rig promotes right after the kill); the supervisor's socket FINs before the link cut (kill order); length-only integrity; one receiver connection, no retry; tmpfs stands in for standby memory (PRD decision 2); no resident standby (QEMU started at promotion); full RAM per cut. Consolidated in TASK-0041.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-A works end to end on the local rig with stock QEMU: periodic whole-machine checkpoints (stop, plug block, migrate to file, cont, ship over repl, store, release), promotion from the last whole file, same connection carries on with every acked ID. poc PASS 30/30, planted early release FAIL naming ID K 10/10, gate oracle clean; both in just e2e. Pause p50 72 ms (QEMU save 84%), 22 MB per cut, hold p50 204 ms, failover p50 1.58 s (QEMU start 0.93 s + client retransmit 0.6 s). Hardening in TASK-0041.
<!-- SECTION:FINAL_SUMMARY:END -->
