---
id: TASK-0113
title: Kernel-answered liveness probe as a confirm step before fencing
status: To Do
assignee: []
created_date: '2026-12-14T06:25:30Z'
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
- [ ] #1 Falsifier, no code: ping -i 0.01 across the replication link during the load-100 stress cells; compare max echo gap per second with the heartbeat gap log; if echo gaps also reach 30 ms or more, record and stop
- [ ] #2 Otherwise: false promotions and kill->reply at load ~100 before/after in eval/comparison.md
<!-- AC:END -->
