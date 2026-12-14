---
id: TASK-0140
title: 'Two physical hosts: the acceptance journey over real NICs, power pulled'
status: To Do
assignee: []
created_date: '2026-12-14T22:18:58Z'
updated_date: '2026-12-14T22:19:56Z'
labels:
  - mvp
  - needs-human
dependencies:
  - TASK-0011
  - TASK-0137
priority: high
ordinal: 138000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD milestone 3. Everything so far ran in network namespaces on one kernel: one clock, veth links, a tc drop as the fence, tc mirred as the journal mirror. First run on two machines plus a witness box and a client: nodes started by bennu-node from config, guest on a bridge/tap per host with the same MAC and IP, announce-self relearning a real switch, replication over a real link, the fence TASK-0011/0012 chose. Start without the packet journal (failover then waits for the client's TCP retransmit, about 220 ms on the rig; inside the 1 s target) and add it only if the lab can mirror client frames (TASK-0097). Expect to find: clock domains across hosts (TASK-0031), CPU model differences (PRD decision 3), switch MAC-learning delay, NIC offload frames the journal cannot carry. Blocked on hardware (TASK-0011).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Reference workload, primary's power pulled at ack K, 10 runs: same connection resumes on the standby, no acknowledged ID missing (the checker on evidence from the client host and the switch or client-side capture), failure -> next reply distribution recorded
- [ ] #2 One replication-only partition run on the hardware: one emitter, by capture
<!-- AC:END -->
