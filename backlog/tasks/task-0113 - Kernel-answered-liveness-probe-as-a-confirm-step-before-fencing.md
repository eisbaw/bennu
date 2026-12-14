---
id: TASK-0113
title: Kernel-answered liveness probe as a confirm step before fencing
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T06:25:30Z'
updated_date: '2026-12-14T12:04:24Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 112000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). The standby (or witness) probes and the primary's kernel answers (ICMP echo / ARP on the heartbeat band), so no userspace thread must win a CPU. When the 50 ms detector fires, one probe with a short deadline confirms before the claim: an isolated sender stall (H-4ed38c0c) becomes a refused claim, not a failover. If echo gaps under load stay in the low ms, the timeout could drop to 15-20 ms. Risk: softirq deferred to ksoftirqd under load; veth may differ from a real NIC; the probe deadline adds to true failovers unless hidden by parallel prep. Related: TASK-0110, TASK-0072 (hung QEMU stays a separate progress check).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Falsifier, no code: ping -i 0.01 across the replication link during the load-100 stress cells; compare max echo gap per second with the heartbeat gap log; if echo gaps also reach 30 ms or more, record and stop
- [x] #2 Otherwise: false promotions and kill->reply at load ~100 before/after in eval/comparison.md
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Falsifier: ping -D -i 0.01 standby->primary repl (ICMP in the heartbeat band) during load-100 stress; compare per-second echo gap/RTT with heartbeat gaps. 2. If echo stays low: on expiry the detector sends one ICMP echo (raw socket, ~10 ms deadline) before stop_acks/claim; an answer refuses the claim and re-arms; at most N refusals in a row, then claim. 3. Interleaved before/after at load ~100: false promotions, kill->reply. 4. Shorter timeout with the probe.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Falsifier (AC1) not met: echo RTT <= 2.2 ms in 1073 windows incl. all 13 with heartbeat gaps >= 30 ms and all 8 false detections' silences (hyp H-5e8fd023 supported 0.8). Built: probe.rs (raw ICMP, 10 ms deadline, late queued replies count), detector refuses at most 3 claims in a row (PROBE_MAX_REFUSALS) then claims; no-generation check moved after the probe (seed stalls). Measured at load ~100: before 3/120 false, probe 0/120 with 4 refused claims, probe at 25 ms 0/60 with 4 refused; +11 ms heard->detected; kill->reply unchanged within noise; 25 ms not adopted. Limit: the rig shares one kernel for both nodes; lab must repeat the falsifier. eval/comparison.md 'A kernel-answered probe before the claim'. Gotcha: nsenter into rig namespaces from outside needs -U --preserve-credentials (setgroups denied).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Kernel-answered ICMP confirm step before the claim (probe.rs; 10 ms deadline; at most 3 refusals in a row). Falsifier not met on the rig (echo RTT <= 2.2 ms while heartbeat gaps reached 89 ms). Load ~100: false detections 3/120 before, 0/120 with the probe (4 refused claims); +11 ms per true detection; 25 ms timeout tried, not adopted. Rig-only: one shared kernel; lab must repeat.
<!-- SECTION:FINAL_SUMMARY:END -->
