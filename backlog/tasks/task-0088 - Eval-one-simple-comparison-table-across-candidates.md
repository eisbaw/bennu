---
id: TASK-0088
title: 'Eval: one simple comparison table across candidates'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T22:05:03Z'
updated_date: '2026-12-14T04:38:11Z'
labels:
  - infra
  - wave-4
dependencies:
  - TASK-0080
ordinal: 87000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner: no harness overengineering. Keep it minimal: reuse the existing measurement recipes (poc-policies / poc-soak / poc-silence reports). A small recipe or script runs each candidate setting on the txn and RAM-writer workloads (plus the realistic writer from TASK-0087 once it exists), about 3 seeds, and prints one markdown table: pause, hold, kill -> next reply, bytes/s. Domination is judged by reading the table; there is no framework, no config schema and no automated Pareto logic. Commit the table under eval/ with the commit hash and host load.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 One command prints the markdown table for the current candidates; the table is committed under eval/
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed: eval-<fused|unfused|periodic>-<txn|writer|kv> (production path without the plant, detector promotion, judged as poc-c-production, kill on ack 150, writes measure+candidate), bennu-rig eval-report (markdown table, ranges over runs), just eval-table N (heads the table with commit, qemu commit, loadavg before/after, CPUs). Table committed as eval/comparison.md (c1106a2): commit fe3f8db, load 5.3 -> 8.5 of 48 CPUs, 27 runs, 0 failed. Reading: fused vs unfused differ by ~0.6-1 ms pause p50 (4.2-4.7 vs 5.0-5.7 txn; 7.7 vs 8.3 writer) and nothing visible in hold, MB/s, txn/s or guest work; periodic halves txn/s (hold 39 ms vs 9-11) and ships less under txn/kv; kill -> next reply 219-248 ms everywhere, dominated by TCP RTO (periodic slightly later). Guest work rate: kv 1560-1645 puts/s of 2000 offered, writer ~81-82k of ~102k page writes/s, little difference between candidates at this scale. Periodic was trivially available (--policy periodic). Gate on merge ba8e9a0: e2e exit 0, 49 checks.

Orchestrator pruning (2026-12-14), read from eval/comparison.md:
(1) Unfused cut: dominated by fused (pause 0.6-1 ms worse, the same elsewhere). Dropped as a candidate; kept only as the cross-check/debug path.
(2) Periodic policy: holds replies ~39 ms against ~10 ms and halves txn/s. It uses less bandwidth only because it serves fewer transactions. Dominated for the goals; dropped (already superseded by output-bg in decision 8).
(3) Failover is ~220 ms for every candidate (the client's RTO floor). Only PoC-J (TASK-0081, after the fence TASK-0066) can move it.
(4) The realistic kv writer changes ~136 B per dirty page (p50 57, p90 233) out of 4096, so a sub-page delta could cut kv bandwidth by roughly 10-30x (estimate). PoC-H is promising for the one cost nothing else reduces, the busy guest's hot set. Pulled back from wave 5 to wave 4.

Orchestrator pruning round 2 (2026-12-14): PoC-J (packet journal) dominates fused/fenced. It is equal on pause, hold and bandwidth, and failover drops from ~220 ms to 77-91 ms (p50 ~83). It joins the default path. Next failover lever: the detection timeout (~47 ms) and the test-only device-state save-back (TASK-0096).

Orchestrator pruning round 3 (2026-12-14), PoC-H: zlz4 is dominated by xlz4 on bytes (all workloads) at similar CPU, except that it needs no 128 MiB shadow. Dropped unless shadow memory matters. xlz4 vs raw: neither dominates on the veth rig (25-80x fewer bytes, but 1-3 ms more CPU and a slightly longer hold). It must be judged on a bandwidth-limited link, done in the shaped-link round together with PoC-G.

Orchestrator pruning round 4 (2026-12-14), shaped links: on 1 Gbit links xlz4 beats raw on hold, bytes and txn/s (not strictly, since raw keeps the CPU and memory advantage). Decision: xlz4 is the default for any non-local replication link, raw on veth. PoC-G (K=2) is dominated on every tested link, because with synchronous clients batches never overlap. Parked; revisit only with a multi-client or chatty workload (TASK-0102). Remaining candidates to evaluate: PoC-F (pre-ship rounds, TASK-0075) and PoC-I (log, TASK-0078).

Orchestrator pruning round 5 (2026-12-14), PoC-F: not dominated. It is the only candidate that lowers the first reply after a silence while the guest writes (walk B=10: 367-393 -> 86-164 ms; kv B=1: 52-95 -> 30-58 ms), and it is neutral for a steady client and the RAM writer. Kept as an opt-in setting, B stays 1 s. Remaining candidate: PoC-I (log). New priority from this round: the 50 ms detector false-promotes under host load (12/39 eval runs), and suspected bug H-174fae63: after a false self-promotion the standby still committed and acked the old primary's batch.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
One command (just eval-table) prints the candidate table; eval/comparison.md committed with commit hash and host load.
<!-- SECTION:FINAL_SUMMARY:END -->
