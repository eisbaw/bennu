---
id: TASK-0044
title: 'Hardening: PoC-D cut policies and netlink gate driver'
status: Done
assignee: []
created_date: '2026-12-13T12:13:22Z'
updated_date: '2026-12-13T17:53:54Z'
labels:
  - hardening
  - wave-1
  - parked
dependencies: []
ordinal: 44000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Consolidated hardening from TASK-0020 (PoC-D), out of PoC scope:
- netlink.rs recv has no timeout: a request the kernel never answers hangs the supervisor (seen during development with a plain RTM_GETQDISC on the root). Set SO_RCVTIMEO and fail naming the request.
- The output trigger polls the plug backlog every 0.5 ms (about 2000 netlink dumps/s while waiting): CPU on the primary and up to 0.5 ms added hold. The PRD's in-QEMU epoch-tagged egress queue would give an event instead of a poll.
- Frames released but not yet dequeued count as held, so the output trigger can cut an empty epoch (never miss one). Not measured; count empty epochs from the gate oracle pairing.
- The stall watchdog reads the same backlog as the trigger: a broken backlog read blinds both, and only the client's reply timeout remains. STALL is a fixed 1 s.
- Idle detection is a heuristic: vCPU thread schedstat over 2 ms windows, 20% threshold; KVM halt polling inflates busy time; constants untuned; one vCPU only.
- policy::parse silently ignores flags a policy does not use (--period-ms for sense/output, --min-gap-ms for periodic/idle); refuse them.
- The measure scenario fixes the idle window (5 s) and the client think time (10 ms, CLIENT_INTERVAL_MS); results for txn and writer depend on that think time.
- The output policy has a min gap of 0; under the writer workload a gap would trade hold for bandwidth. Not measured (one gap only).
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
From the TASK-0020 reviews (QA + architect), also hardening:
- supervisor::vcpu_thread takes the first "thread-id" substring of query-cpus-fast (depends on QEMU's key order; a wrong pick fails loudly on /proc/0/schedstat): parse the JSON.
- Rtnl::change takes the first datagram as the reply whatever its seq (safe only because every error ends the supervisor); NLM_F_DUMP_INTR is not checked on stats dumps.
- policy::PERIOD and poc::PERIOD_MS are both 50 ms (one constant); start_supervisor always passes --period-ms 50, which sense/output ignore silently.
- If the early-release plant fires on the first epoch, 'first' stays true and the next cut is logged as trigger seed (planted runs only).
- No unit test ties the watchdog to the real backlog while the trigger is blinded (only the e2e journey); stalled_report (poc.rs) and the supervisor's say() each carry the stalled-epoch line format.
- remus-guest write_pages computes pages*4096 unchecked (rig-controlled input).

TASK-0051 triage (owner steer: rapid R&D, no hardening): merged into TASK-0064. Most of 0044 is obsolete with the netlink/sch_plug gate gone from fork runs (decision 14, d9a878d): backlog poll, watchdog reading the backlog, released-but-not-dequeued frames, Rtnl seq/DUMP_INTR and the netlink recv timeout only affect legacy sch_plug runs (PoC-A/A2/D). The cut-policy residue goes to the live cut-policy task.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
closed as merged into TASK-0064: Most of 0044 is obsolete with the netlink/sch_plug gate gone from fork runs (decision 14, d9a878d): backlog poll, watchdog reading the backlog, released-but-not-dequeued frames, Rtnl seq/DUMP_INTR and the netlink recv timeout only affect legacy sch_plug runs (PoC-A/A2/D). The cut-policy residue goes to the live cut-policy task.
<!-- SECTION:FINAL_SUMMARY:END -->
