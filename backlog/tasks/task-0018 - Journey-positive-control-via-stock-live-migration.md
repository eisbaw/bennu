---
id: TASK-0018
title: 'Journey: positive control via stock live migration'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:42:20Z'
updated_date: '2026-12-13T08:11:55Z'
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
- [x] #1 just e2e runs the scenario and asserts verdict PASS on the same connection with all acknowledged IDs present in the standby guest (via the ID query)
- [x] #2 Switch capture shows replies after migration coming from the standby uplink
- [x] #3 Failure to relearn the MAC (announce-self disabled) is shown to produce FAIL, not PASS
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. qmp.rs: minimal QMP client (pure reply/field helpers + thin unix-socket IO), relative socket path with QEMU cwd = vm dir (sun_path).
2. qemu.rs: -qmp and Start::{Boot,Incoming} (-incoming defer); pure test: primary/standby argv identical except -incoming.
3. rig.rs: start_vm(start mode), qmp per VM with transcript, no wait_listening for incoming.
4. scenarios.rs: migration journey: boot primary, incoming standby, client; on ack K start stock migration over repl, wait for completion + destination running, then kill primary (K counted from start, after-ack K). promoted standby after the kill, query, captures, checker. Record query-migrate stats in 'migration' artifact. AC2 capture assertion.
5. Planted migration-no-announce (announce-rounds=0 on destination): measure what really happens; expected verdict from evidence. Report honestly if it cannot bite.
6. journey.expected (acceptance-only commit, --no-ff branch), selftest steps + replay list, gaps requires query for promoted runs.
7. hyp evidence on bridge flush claim; forward notes to 0019/0024.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0006: the checker requires every manifest link of the primary to end the rig log down (else INVALID kill-incomplete). The AC3 idea of keeping the primary uplink up (announce test) conflicts: list only the links the scenario takes down in the manifest, or propose a format v2 (acceptance/ commit). PASS also needs 'first-reply-after-kill <promoted>' from the switch capture and 'emitted-after-kill <primary> 0'.

forward-carried from TASK-0005: rig cuts are tc drops on the switch-side port, not link-down, so the bridge keeps the primary's learned MAC: the PoC comment's 'keep the uplink up' worry is moot, and a missing announce does show (the move scenario proves an unannounced guest is unreachable while the switch still points at primary-up). Kill = Rig::kill_node (cuts, then SIGKILL). Captures sit in front of the cut; first-reply-after-kill and emitted-after-kill come from Rig::log_capture_evidence.

forward-carried from TASK-0006 (formats v2): rig.log v2 and query v2 (acceptance/FORMATS.md). The checker now needs: 'kill <primary> after-ack <seq>' with that ack in the client log at or before the kill; 'dead <primary>'; links cut before the kill; the query run after the client's end (its start stamp must be later than the end and the kill); 'emitted-after-kill' for EVERY manifest node, written after the query's done; a non-promoted standby emitting is FAIL unpromoted-node-emitted. Rig log lines are stamped when written; a captured frame's time goes in the first-reply-after-kill field. An ack at exactly the kill instant counts as before the kill.

forward-carried from TASK-0004: needed before migration: (1) guest VMs have no QMP yet; add -qmp unix:<vm-dir>/qmp.sock,server=on,wait=off in qemu::guest_args (opt_path refuses commas; mind the 108-byte sun_path limit with deep target/ paths). (2) Rig::boot_vm only does a fresh boot and waits for the guest's console ready line, which an -incoming target never prints; split it into start (Boot | Incoming(uri)) and wait-ready. (3) Primary and standby argv must be identical except console path, QMP path and -incoming; add a pure test. The guest IP and MAC come from the kernel command line and QEMU's -device mac=, and boot parameters only take effect on a fresh boot (a migration target runs the source's RAM). (4) The persistent tap 'guest' outlives QEMU: a second VM on the same node needs the tap reused or deleted in reap_guest, and a per-instance vm dir.

forward-carried from TASK-0008: (1) Template: scenarios::unprotected (schedule, params, manifest, client, ack-trigger loop, kill, stop_captures, log_capture_evidence, then 'remus-harness check --run <out>' and journey_mismatch against a line in acceptance/journey.expected; a 'migration PASS' line parses: PASS with no codes). Add the new scenario name to scenarios::NAMES and to selftest::replay_journeys' list. (2) Order for a PASS run: client ends, then 'remus-harness query --node <promoted> --out <out>/query', then stop_captures + log_capture_evidence (capture lines must be stamped after the query's done). judge_run includes 'query' iff the file exists. Log 'promoted <standby>'. (3) Seam in rig.rs: boot_vm = start_vm + wait_listening (add_tap separate). An -incoming target is a second start mode in start_vm (qemu::guest_args gets -incoming and -qmp unix:<vm-dir>/qmp.sock; mind sun_path 108 bytes) and must not call wait_listening (a target never prints the ready line). vm_dir(node) and qemu::TAP are per node: a second VM on one node needs its own dir and the tap reused, and two VMs at once on a node would clash on the tap name. (4) artifacts::gaps does not require 'query'; add it for PASS runs. (5) Schedule now leaves 100..130 transactions after the kill ack (about 1 s at 10 ms) so a slow kill still lands while the client sends (QA saw 0.57 s trigger latency under load; TASK-0037). In a PASS run all of them go to the standby, so the run takes about 1 s more. (6) params records remus-commit and the qemu file the binary's sha256.

Implemented (branch task-0018-migration, merged --no-ff as c516974: acceptance 8a7d4ac, code 6e4911f). Gate: nix develop -c just e2e exit 0, selftest 15 checks, 2m35s wall under host load average ~65.

Kill vs migration (decision): the kill stays "on the K-th ack": K counts from the run start and comes from the seed schedule, the rig logs 'kill primary after-ack K', and ack K comes before the kill. But the kill waits for the switchover: on ack K the rig issues QMP migrate on the primary, polls query-migrate until 'completed', then query-status on the target until 'running', and only then runs kill_node. The standby therefore serves from the switchover, a few ms before the kill. 'promoted standby' is logged right after the kill (rig log v2 forbids it earlier); a note line and the 'migration' artifact give the switchover time (target-running-t, migrate-t). Rejected: migrating at ack M and killing at K = M + window. K must be in the manifest before the client starts, and in the planted run the acks stop at the switchover, so the kill would never trigger.

AC3, how it was made to bite: with the stock client (delayed ACKs piggybacked on the next TXN), announce-rounds 0 did NOT reliably give FAIL. 7/9 seeds PASSed: the guest retransmitted its last reply (its ACK was in the TXN lost to the stopped source) 191-212 ms after resume, which relearned the MAC at the switch. 2/9 FAILed only because that retransmit came about 900 ms late, after the client's third retransmit. Fix: the client sets TCP_QUICKACK after every reply (one setsockopt via extern "C"; std has no binding, the workspace has no libc crate), so the guest holds no unacked data between transactions. Result: planted FAIL reply-timeout query-failed in 18/18, standby silent (no frame at all); honest PASS 12/12 with the same client. hyp H-b87cb530 (supported, A-0901ec03); residual race H-ea44b12a (untested; about 1% estimated, 0/18 seen).

AC2: scenarios::migration asserts via capture::takeover that, from the migrate command on, the standby sent RARP before its first reply and that no other node replied to the client after the standby's first frame. The gate run had 112 replies via standby-up, 0 via others, 2 RARP before the first reply.

PoC-review comment: the rig cuts with tc drops, so the primary's switch port stays up and the bridge keeps the MAC; the planted variant therefore tests what the comment wanted (guest gone, port alive). The bridge-flush-on-link-down claim (E-e340496e) was not exercised (the rig never takes a port down); observation E-f014c913.

Gotchas: (1) A full-size capture of the ~1 Gbit/s migration stream on primary-repl dropped frames (the selftest correctly failed). Captures now use -s 256 -B 8192, which also shrinks repl pcaps from 22 MB to small. (2) The target resumes about 1 ms before the rig sees 'running', so the takeover window starts at the migrate command, not at running. (3) QEMU runs with cwd = vm-<node>/: qmp.sock and console.log are relative, so argv is identical across nodes and runs and sun_path cannot overflow. The rig connects via /proc/self/fd/<dirfd>/qmp.sock. (4) QEMU v11.1.4 sends announce-self in process_incoming_migration_bh even when the target stays paused (code reading); that matters for PoC-A.

Baseline (stock migration, 128 MiB guest, default parameters: max-bandwidth 128 MiB/s, downtime-limit 300 ms, 21 honest runs): QEMU downtime 4-60 ms (mostly 4-12), total 133-227 ms, about 22.4 MB transferred of 134.75 MB RAM. Gate run: downtime 24 ms, total 186 ms, 22408055 bytes, failover latency 35 ms. Each run's 'migration' artifact has these numbers plus the raw query-migrate / migrate-parameters replies.

Limitations: the takeover counters and the 'migration' artifact are rig evidence, not checker input (formats untouched). The 'migration' artifact is not in artifacts::fields (scenario-specific). No independent review subagents were run by the implementer.

Reopened by orchestrator: QA NO-GO, gate step migration-no-announce flaky (~5-10% wrong verdict over 200 seeds); honest migration INVALID 3/10 under load (ack-before-reply-frame race: standby serves before kill). Fix dispatched.

Rework after QA NO-GO (orchestrator directions A-E).

A. Composition in the PoC shape. The target starts with '-S -incoming defer' and announce-rounds 0: QEMU announces when an incoming load finishes, even while paused, which would make a paused standby emit. On ack K: stock migration; the rig waits until the source is postmigrate and the target loaded and paused. Then the kill per rig log v2 (cuts, 'kill primary after-ack K', SIGKILL, dead), then promotion: cont, 'promoted standby', QMP announce-self with QEMU's default rounds (50/550/5/100). Asserted: the standby emits nothing before the kill. This removes QA's ack-before-reply-frame INVALID. The 'migration' artifact (v2) records ack-k, migrate, loaded, kill, promoted, announce and release times, the service gap (last primary reply to first standby reply at the switch) and the takeover counters.

B. migration-no-announce is deterministic by design and stays in the gate. Promotion without announce-self. The client holds after ack K until promotion (new client options --hold-after-ack/--hold-file; params records client-hold-after-ack), so the moved guest has nothing in flight and nothing of its own to send. The query uses a 1 s timeout and finishes 2.7-3.1 s after ack K, at least 1.9 s before the guest's ARP neighbour probe (5 s after its last frame, QA cause (b)). The rig asserts the standby emitted nothing before the query's own 'done' stamp. It uses the file's stamp, not the process exit: under disk load the query process exited about 11 s after its 'done'. What AC3 proves now (journey.expected wording): a promotion that does not relearn the guest's MAC at the switch gives FAIL. It does not prove that a missing announce always fails: a guest that sends on its own relearns the switch without one (hyp H-b87cb530).

C. Rig-side single-emitter check (capture::two_emitters must be absent) in every journey (unprotected, migration, migration-no-announce). Plant: migration-source-resumed (both copies cont and announce before the kill). The rig must flag it naming primary and standby; the checker does not judge it (it only looks after the kill).

D. Kill latency: Rig::cut_all applies all of a node's cuts with one 'tc -batch' (TASK-0037 AC1 in part), and every journey logs 'kill latency: ack K at t, kill at t: N us'. In the migration journey the client stalls at the switchover (its transaction is lost in the stopped source), so it cannot run out of transactions after the switchover. Before it, the rig fails at once, naming the cause, if the client ended during the migration. The positive control uses the client's default 10 s reply timeout. Under load average ~146 one honest run with 1.5 s gave FAIL reply-timeout: the rig took 1.67 s from target loaded to the kill, and TCP backoff only retries at 0.2/0.6/1.4/3.0/6.2 s. The planted run keeps 1.5 s (it must end inside the quiet window).

E. params: 'client-ack quickack' and 'client-hold-after-ack <K|none>'.

Also: honest runs show the target can send a pending reply at 'cont', before announce-self. The RARP assert is now "a RARP after promotion"; the before-first-reply counters only record the order.

Commits: acceptance 6a97346, code e110ff6, merge --no-ff 7f6bd71. Gate: nix develop -c just e2e exit 0, selftest 19 checks, 2m06s.

Soaks (frozen binaries, run in parallel, host load average 53-146):
- migration-no-announce: 200/200 FAIL reply-timeout query-failed (seeds 1001-1200, four parallel streams); the standby emitted no frame in any run; query done 2.7-3.1 s after ack K. With the final binary: 20 more under 48 extra busy loops plus 10 more, all FAIL.
- migration: 20/20 PASS (seeds 2001-2020, 1.5 s timeout binary). Under 48 extra busy loops: 19/20 with the 1.5 s timeout (the one FAIL is described under D), then 30/30 PASS with the final 10 s timeout binary (seeds 4001-4030).
- migration-source-resumed: 10/10 flagged.
- A first batch with two over-strict asserts (RARP before the first reply; query end taken at process exit) aborted 4 runs; those asserts are fixed. That batch had 162/162 judged planted runs FAIL; its 3 planted aborts had query done 2.3 s before the guest's ARP probe.
Numbers, unloaded (20 runs): downtime 6-38 ms, total 140-216 ms, about 22.4 MB, ack K to kill 162-407 ms, service gap 213-430 ms, failover latency 92-329 ms. Loaded (30 runs): downtime 9-95 ms, total 165-592 ms, ack K to kill 214-2632 ms, failover latency 34-1177 ms. The service gap is mostly the client's TCP retransmit timeout for the transaction lost in the stopped source.

Known gaps: the plant's quiet window rests on Linux delay_first_probe_time (5 s) in the guest kernel, about 1.9 s of margin as measured; a guest kernel or sysctl change could narrow it. The rig's own latency under extreme load now shows only in failover latency, not in the verdict. The checker itself still cannot see two emitters before the kill; that is a rig check, not a format rule (a checker rule would mean rig log v3).
<!-- SECTION:NOTES:END -->

## Comments

<!-- COMMENTS:BEGIN -->
created: 2026-12-12T23:43:26Z

---

PoC review, unverified: AC 3 may not bite as written. If stopping the primary takes its switch port down, the bridge is expected to flush that port's learned MAC and flood the client's next frame, which reaches the standby without any announce, giving PASS. To make the fixture fail for the right reason keep the primary's uplink up (guest gone, port alive) with announce-rounds=0. Same effect in failover runs: kill = SIGKILL + link-down may hide a missing announce on the local rig, so PoCs record from the switch capture whether an announce was seen before the first reply.

---
<!-- COMMENTS:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Reworked after QA NO-GO. The migration journey runs in the PoC shape: paused target (-S, silent while loading), stock migration on ack K, kill per v2, then cont + promoted + announce-self, so the standby emits nothing before the kill. migration-no-announce promotes without announce while the client holds after ack K (quiet guest) and the query runs inside the guest's 5 s ARP-probe window: 200/200 FAIL reply-timeout query-failed in the soak, plus 30 more. It proves that a promotion that does not relearn the guest's MAC gives FAIL; it does not prove that a missing announce always fails. Rig-side single-emitter check in every journey, with the migration-source-resumed plant (flagged 10/10). Cuts in one tc -batch with the ack-K-to-kill latency logged; params records client-ack quickack and the hold. Positive control: 20/20 PASS idle with the 1.5 s reply-timeout build; under 48 extra busy loops 19/20 with 1.5 s (the rig took 1.67 s to kill), hence the 10 s timeout, then 30/30 PASS with the final build. Gate 19 checks, 2m06s.
<!-- SECTION:FINAL_SUMMARY:END -->
