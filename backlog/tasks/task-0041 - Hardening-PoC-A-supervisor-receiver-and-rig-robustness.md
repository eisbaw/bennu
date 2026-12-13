---
id: TASK-0041
title: 'Hardening: PoC-A supervisor/receiver and rig robustness'
status: To Do
assignee: []
created_date: '2026-12-13T09:22:26Z'
labels:
  - hardening
  - wave-1
dependencies: []
ordinal: 41000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Consolidated hardening ideas from TASK-0019 (PoC-A), deliberately out of PoC scope:
- Kill order realism: the rig SIGKILLs the supervisor before cutting links, so its socket FINs over the replication link before the cut (a power loss would not). The receiver treats EOF like a cut, so verdicts are unaffected. Split Rig::kill_node so the cut precedes all process kills.
- Checkpoint integrity: the transfer checks length only (TCP checksum otherwise); add a CRC or hash of the sealed file if checkpoints ever cross a real network.
- Receiver accepts one connection; a supervisor reconnect (retry after a transfer error) is not handled: PRD 'transfer interrupted: keep the batch and retry'.
- Gate tc spawns cost ~4.6 ms p50 (block) plus release + drop-check spawns per epoch (H-4ab51b6f: persistent netlink / tc -batch).
- Supervisor polls query-migrate/query-status at 0.5 ms; QMP events would remove the poll.
- Capture capacity: the replication segment needed MTU 9000 and a 32 MiB ring so tcpdump keeps up with ~1 GB of checkpoint stream per run on a loaded host; a bigger guest or faster cuts will hit it again. Consider not capturing the repl stream payload at all (filter) with an explicit statement of what is lost.
- Early-release plant arming relies on the client hold after ack K-1 (deterministic); the rig-side checks (early release in gate.log before ack K, ID K named missing) guard it.
<!-- SECTION:DESCRIPTION:END -->
