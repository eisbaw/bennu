---
id: TASK-0020
title: >-
  PoC-D: cut policies measured on the delta PoC (bandwidth, hold time, pause
  count)
status: To Do
assignee: []
created_date: '2026-12-12T22:53:16Z'
updated_date: '2026-12-13T11:17:06Z'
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
- [ ] #1 Each policy is a supervisor setting and passes the acceptance checker on the local rig with a kill after K acks
- [ ] #2 Policy (d): a fixture where a held packet does not trigger a cut fails loudly (stalled epoch reported), proving the trigger sees what the gate holds
- [ ] #3 Bandwidth, bytes per checkpoint, checkpoints per second and packet hold time measured per policy and workload; raw data committed
- [ ] #4 hyp assessment compares policies with linked evidence and names the default to carry into PoC-C and why
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0023: per-epoch gate overhead is ~13 ms of tc process spawns (block + release + drop check), measured on the rig; packet hold time per cut policy includes it. A faster driver is hyp H-4ab51b6f.

forward-carried from TASK-0019: PoC-A at a 50 ms period: cut-to-release 172 ms p50, so the cycle is 200 ms p50 (3 of 4 ticks skipped) and the hold 204 ms p50; one request/reply txn per cycle. The client's RTO grows to ~0.86 s under that hold, which then dominates failover-to-next-reply (hyp H-8f2a11f4): hold time is a failover-latency input, not only steady-state latency; record the client RTO (client-up capture) per policy. Raw per-epoch data format: checkpoint::EpochRecord in supervisor.log; remus-rig poc-report gives the distributions; skipped ticks are recorded per epoch.

forward-carried from TASK-0024: measure cut policies on the delta path (just poc-soak N poc-a2). With 0.5 MB batches the epoch cycle equals the 50 ms period (no skipped ticks) and cut-to-release is 19 ms, so packet hold (p50 40 ms) is now dominated by waiting for the next tick: on-external-observation cutting or a shorter period is the lever for reply latency; per-cut fixed costs are ~11.5 ms pause and ~13 ms of tc spawns.

forward-carried from TASK-0022: PoC-C (supervisor --capture cut, scenario poc-c-unchecked) is the cheapest capture now: pause p50 ~12.9 ms = stop 1.4 + tc block 3.4 + x-remus-cut ~7 (device save 4.4 fixed, dirty sync 0.1, copy ~0.9 at ~64 pages) + cont 0.6; batch ~0.39 MB; hold p50 ~40 ms is mostly waiting for the 50 ms tick, so the cut policy (cut-on-output) is now the main lever for hold time. x-remus-cut is policy-free: any trigger can call it with the VM stopped. Fixed costs left per cut: device save (~4.4 ms) and gate tc spawns (H-4ab51b6f).
<!-- SECTION:NOTES:END -->
