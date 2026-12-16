---
id: TASK-0132
title: 'Primary cut from its clients: an outage nobody detects'
status: Done
assignee: []
created_date: '2026-12-14T21:54:59Z'
updated_date: '2026-12-16T11:41:45Z'
labels:
  - wave-4
dependencies: []
priority: medium
ordinal: 130000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Partition matrix (TASK-0067, partition-client-cut): with the primary's client link cut and the replication link up, heartbeats, acks and the probe all flow, so the standby never detects and the client times out (FAIL reply-timeout, declared). Decide whether takeover on client-path loss is in scope (a client-side reachability signal to the witness, or a probe from the standby's uplink to the client segment) and build it or record the decision in the PRD.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Decision recorded in PRD open decisions
- [x] #2 If in scope: partition-client-cut declares a promotion and passes
- [x] #3 If in scope: a planted 'primary steps down while the standby's uplink is also down' is refused by the witness (no promotion, primary keeps serving), red then green
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: medium: a dead uplink on the primary is a common real fault. Cheapest candidate if in scope: the supervisor watches the uplink's carrier (and optionally pings the gateway) and steps down by stopping heartbeats; the witness and fence path is unchanged.

Fable backlog refinement 2 (2026-12-15): stays medium. The owner's witness decision (2026-12-15) drops the witness-chosen switchover, so this no longer rides on TASK-0151. Cheapest in-scope form with TASK-0150 in place: the primary's supervisor watches its uplink carrier (optionally one gateway ping) and stops heartbeating to both the standby and the witness when it is gone for a bound; both detectors then agree and the ordinary claim, fence and promotion follow. The standby's own uplink must be up for that to help: the standby reports its carrier in the claim, the witness refuses a claim from a standby without one.

Decision 2026-12-16 (orchestrator via mark-emulator, KISS): in scope for MVP, cheapest form only: primary supervisor watches its uplink carrier and stops heartbeating to standby and witness after a bound; claim carries the standby's carrier; witness refuses a claim without it. No gateway ping, no new detector.

Done (merge on master, see git log): uplink.rs watches the client uplink carrier (SIOCGIFFLAGS IFF_UP+IFF_RUNNING); down for UPLINK_DOWN 50 ms, both heartbeat senders go silent; the existing silent-bound claim, fence, grant, promotion runs unchanged. Claims carry 'uplink up|down'; witness decide() refuses another node's claim without uplink up. Node config 'uplink <if>' required. AC1: PRD open decision 4. AC2: partition-client-cut PASS 3/3 (seeds 1-3), fault to next reply 268-275 ms at load 16-35; red with the heartbeat silence disabled: no promotion within 30 s. AC3: partition-client-cut-standby-down (planted false-uplink-down + standby uplink unplugged) PASS 3/3, every claim refused uplink-down, primary serves; red with the witness check disabled: FAIL reply-timeout + outcome-mismatch. Both in the e2e selftest (e2e exit 0, 252 s). Follow-ups: TASK-0183 (claim at once instead of waiting out the silent bound), hyp H-d891880a (lab NIC carrier semantics, bond/bridge/VLAN uplinks).
<!-- SECTION:NOTES:END -->
