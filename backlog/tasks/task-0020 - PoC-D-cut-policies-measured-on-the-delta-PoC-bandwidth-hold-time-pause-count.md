---
id: TASK-0020
title: >-
  PoC-D: cut policies measured on the delta PoC (bandwidth, hold time, pause
  count)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:53:16Z'
updated_date: '2026-12-13T12:25:56Z'
labels:
  - spike
  - wave-1
  - poc
dependencies:
  - TASK-0024
ordinal: 20000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD Decision 8. Runs on PoC-A2 (TASK-0024), not on the fork: its page compare gives exact bytes per checkpoint without waiting for PoC-C, so the policy direction is known before fork work is sized. PoC-A2's pause is inflated by the full compare, so pause length is reported but not used to rank policies; ranking uses bytes/s, bytes per committed checkpoint, checkpoints/s and packet hold time. PoC-C re-measures pause for the chosen default. Policies: (a) periodic, skipped while a batch is unACKed; (b) when it makes sense: previous batch ACKed, or changed pages over a threshold, with a minimum gap; (c) on guest idle (state how idle is detected without a guest agent); (d) on external observation: cut only when output is waiting at the gate; nothing waiting means no client depends on the state. For (d) the trigger must see every packet the gate holds (same choke point, e.g. the plug's backlog or a capture on the same device), or a held packet waits forever; ARP and bare TCP ACKs count as output, so expect a cut per inbound segment unless a minimum gap batches them: measure that. Workloads: idle, transactions, RAM-heavy writer. Expectations and thresholds recorded in hyp before measuring. Timebox: 2 days.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Each policy is a supervisor setting and passes the acceptance checker on the local rig with a kill after K acks
- [x] #2 Policy (d): a fixture where a held packet does not trigger a cut fails loudly (stalled epoch reported), proving the trigger sees what the gate holds
- [x] #3 Bandwidth, bytes per checkpoint, checkpoints per second and packet hold time measured per policy and workload; raw data committed
- [x] #4 hyp assessment compares policies with linked evidence and names the default to carry into PoC-C and why
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Run on PoC-C (supervisor --capture cut), not A2. 1) Supervisor --policy periodic|sense|idle|output as a pure decide() core + thin observation IO (plug backlog via netlink, vCPU schedstat). 2) Netlink gate driver (persistent rtnetlink socket: plug block/release + stats) in the supervisor, tc kept for install; measure block/release before/after (H-4ab51b6f). 3) Guest RAM-writer knob (boot param remus_writer=PAGES:MS). 4) (d) stall watchdog + planted blind trigger (AC2). 5) Acceptance commit (journey/gate expected for poc-d-* scenarios) on a branch, then code, merge --no-ff. 6) hyp expectations before measuring; measure policy x workload (idle, txn, writer), 3 runs per cell, remus-rig policy-report; raw data committed. 7) hyp assessment + default.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0023: per-epoch gate overhead is ~13 ms of tc process spawns (block + release + drop check), measured on the rig; packet hold time per cut policy includes it. A faster driver is hyp H-4ab51b6f.

forward-carried from TASK-0019: PoC-A at a 50 ms period: cut-to-release 172 ms p50, so the cycle is 200 ms p50 (3 of 4 ticks skipped) and the hold 204 ms p50; one request/reply txn per cycle. The client's RTO grows to ~0.86 s under that hold, which then dominates failover-to-next-reply (hyp H-8f2a11f4): hold time is a failover-latency input, not only steady-state latency; record the client RTO (client-up capture) per policy. Raw per-epoch data format: checkpoint::EpochRecord in supervisor.log; remus-rig poc-report gives the distributions; skipped ticks are recorded per epoch.

forward-carried from TASK-0024: measure cut policies on the delta path (just poc-soak N poc-a2). With 0.5 MB batches the epoch cycle equals the 50 ms period (no skipped ticks) and cut-to-release is 19 ms, so packet hold (p50 40 ms) is now dominated by waiting for the next tick: on-external-observation cutting or a shorter period is the lever for reply latency; per-cut fixed costs are ~11.5 ms pause and ~13 ms of tc spawns.

forward-carried from TASK-0022: PoC-C (supervisor --capture cut, scenario poc-c-unchecked) is the cheapest capture now: pause p50 ~12.9 ms = stop 1.4 + tc block 3.4 + x-remus-cut ~7 (device save 4.4 fixed, dirty sync 0.1, copy ~0.9 at ~64 pages) + cont 0.6; batch ~0.39 MB; hold p50 ~40 ms is mostly waiting for the 50 ms tick, so the cut policy (cut-on-output) is now the main lever for hold time. x-remus-cut is policy-free: any trigger can call it with the VM stopped. Fixed costs left per cut: device save (~4.4 ms) and gate tc spawns (H-4ab51b6f).

Implementation (branch task-0020-poc-d: 1617903 acceptance, f34eb16 code, 3564456 hyp data; merge --no-ff pending the gate). Ran on PoC-C (supervisor --capture cut), not A2, per orchestrator; pause is real so it is reported.
- Policies (policy.rs, pure decide()): periodic 50 ms tick; sense = cut as soon as the previous batch is acked, min gap 10 ms after release (the dirty-volume arm of decision 8 can never decide with one batch in flight, so it is not built); idle = 50 ms after the last cut, first 2 ms window with the vCPU thread <=20% on CPU (query-cpus-fast thread-id, /proc/<tid>/schedstat), forced at +50 ms; output = cut only when the plug's own backlog (qlen via netlink dump; every guest frame of every protocol passes it) holds frames, polled every 0.5 ms, min gap 0. Stall watchdog (output): real backlog held 1 s without a cut prints 'stalled-epoch E frames n held-ms t' and the supervisor exits 1.
- Enabler: netlink gate driver (netlink.rs, persistent rtnetlink socket in the supervisor). Measured before/after in the same campaign: block p50 2.5-4.8 ms (tc) -> 0.06-0.12 ms; release+drop check 5.2-9.8 ms -> 0.12-0.28 ms (H-4ab51b6f supported). Gotcha: a plain RTM_GETQDISC on the root got no reply (recv hung); stats come from a dump as tc does. just netlink-check runs it against a real plug.
- Guest knob remus_writer=PAGES:MS (writer workload = 1024 pages every 10 ms + the txn client).
- AC1: poc-d-{periodic,sense,idle,output} 3/3 PASS each (seeds 11-13, just poc-soak), failover 212-325 ms. e2e locks poc-d-output.
- AC2: poc-d-output-blind-trigger 3/3: after ack K the trigger is blinded; the watchdog reports stalled-epoch (7 frames, 1000 ms), supervisor exits 1, promoted = stalled-1, checker PASS (blind trigger is a liveness bug, not an output-commit one; only the watchdog shows it). In e2e.
- AC3 (just poc-policies 3 1, 42 runs, 0 failed; raw data hyp D-c4c02596 (runs tar.xz), D-8d80e70d (report), journeys D-37cca767). Ranges over 3 runs, netlink gate:
  periodic: idle 4.08 MB/s, 204 KB/ckpt, 20 ckpt/s; txn 8.1 MB/s, 407 KB, 20/s, hold p50 38.3-39.3 (max 53-64), pause p50 6.7-13.7, 19.4 txn/s; writer 46.2 MB/s, 4637 KB, 10/s, hold 89 (max 102-162), pause 11.3-17.3, 9.6 txn/s.
  sense: idle 7.9-10.2 MB/s, 200 KB, 39-51/s; txn 15.2-19.0, 361-394 KB, 41-48/s, hold 9.9-25.5 (max 25-50), pause 5.8-7.4, 27-43 txn/s; writer 63.1-65.4, 4593 KB, 13.7/s, hold 60-117, 8.6-12.9 txn/s.
  idle: idle 3.99-4.02 MB/s, 205 KB, 19.4/s; txn 7.9, 402 KB, 19.6/s, hold 40.9-41.1 (max 52-61), pause 6.8, 19.1 txn/s; writer 63.6-78.7, 4586 KB, 13.8-17.1/s, hold 104-121, 6.9-8.5 txn/s.
  output: idle 0 MB/s, 0 ckpts (the guest emits nothing); txn 15.1-18.9 MB/s, 401 KB, 36-47/s, hold p50 10.7-15.6 (max 16-33), pause 5.9-10.0, 36-46 txn/s; writer 54.1-66.2, 4636 KB, 11.6-14.3/s, hold 59-75 (max 72-95), pause 10.9-18.5, 11.5-14.0 txn/s.
  tc gate (txn): periodic hold 38.9-39.4 (unchanged, tick-bound); output hold 17.0-38.8, 19-36 txn/s (the gate cost is paid per transaction).
  Pause split p50, output txn: stop 1.10 + block 0.08 + x-remus-cut 4.96 (device save 3.05, copy 0.65 at 67 pages) + cont 0.48 = 6.7 ms; ship+ack after cont 4.6 ms. Writer (1096 pages): x-remus-cut 9.5 (copy 5.0), pause 11.3; ship+ack 49 ms for 4.6 MB (~95 MB/s) dominates cut-to-release and hold.
- AC4: hyp H-51135aef supported by the rule registered before measuring: default = output (on external observation). sense disqualified (ships 2-2.5x periodic when idle); output has the lowest txn hold (10.7-15.6 vs 38-41) and ships 0 when idle; under the writer it costs 1.17-1.43x periodic's bandwidth yet still holds less. Also H-1a3ef9fe (hold halved), H-7d3f81f8 (idle ~0), H-2f716015 (squash on a live guest: KB/ckpt within 1.1% across policies) supported.
Limits: local rig, loaded host (load avg 14-50), 3 runs per cell; one silent guest (a chatty guest makes output cut per frame); client think time fixed at 10 ms; output min gap only 0 measured; idle detection heuristic. Supervisor default policy stays periodic (existing scenarios unchanged); poc-d-output selects output. Hardening parked: TASK-0044.

Review (mped-architect + qa-test-runner, parallel, on f34eb16): no gate-breaking finding. Fixed on the branch: WRITER doc (400 MiB/s of pages dirtied, 100 KiB/s of stores), measure doc placement, policy-report counts in-window frames never released (0 in all 42 runs; table unchanged) and prints '-' instead of a 0 pause for runs without cuts; tests: seed cut inside the window and a frame outside it; just netlink-check now holds and releases real datagrams (block, release-one, release-all, sent/backlog counters). AC2 wording (architect): the plant blinds the trigger's use of the backlog, not its source; it proves a stall the trigger misses is reported. That qlen sees every held frame rests on the plug being the only egress of the uplink (br0 no STP, IPv6 off) plus poc-d-output passing with the gate oracle. Idle 0 MB/s under output is a deferral: the next output pays the accumulated dirty set (unmeasured; hyp gaps G-4be7da3c, G-b200882f). H-51135aef re-assessed supported (0.75) with these qualifications. Rest filed to TASK-0044.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
PoC-D on PoC-C (x-remus-cut). Supervisor --policy periodic|sense|idle|output (pure policy.rs) plus a netlink gate driver (block+release+stats <0.4 ms/epoch vs 8-14 ms with tc), a guest RAM-writer knob and a stall watchdog for the output policy. AC1: poc-d-{periodic,sense,idle,output} 3/3 PASS each. AC2: poc-d-output-blind-trigger 3/3 reports the stalled epoch and ends the supervisor (in e2e with poc-d-output). AC3: 42 measurement runs (3 per policy x workload, plus tc baseline), raw data in hyp D-c4c02596/D-8d80e70d/D-37cca767. AC4: H-51135aef supported: default = output (txn hold p50 10.7-15.6 ms vs periodic 38-39, 0 MB/s on a silent guest, 1.2-1.4x periodic bandwidth under the RAM writer); sense disqualified (2-2.5x periodic when idle). Commits 1617903, f34eb16, 3564456, 6a9e28f, merge 7c0a457 (e2e 33 checks, 185 tests). Hardening parked in TASK-0044.
<!-- SECTION:FINAL_SUMMARY:END -->
