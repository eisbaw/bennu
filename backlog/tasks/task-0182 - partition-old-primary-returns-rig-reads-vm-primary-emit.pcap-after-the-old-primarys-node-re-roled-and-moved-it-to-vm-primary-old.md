---
id: TASK-0182
title: >-
  partition-old-primary-returns: rig reads vm-primary/emit.pcap after the old
  primary's node re-roled and moved it to vm-primary-old
status: Done
assignee:
  - '@claude'
created_date: '2026-12-16T08:48:41Z'
updated_date: '2026-12-16T10:24:31Z'
labels:
  - hardening
  - flake
dependencies: []
ordinal: 178000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Seen in the TASK-0181 e2e (target/e2e/20261216T094246-1464431/partition-old-primary-returns, load ~100): the old primary's links are restored after the fence; its supervisor reads the lease and exits 4 (lost the lease) at ...714.14 before the rig's sup.end(); the node re-roles to standby term 2 (node-primary.log 'role standby term 2', TASK-0170 moves the VM dir to vm-primary-old and starts a fresh QEMU in vm-primary). The rig's emitter path was fixed at start (fence.rs Emitter::Dump(rig.emit_dump(PRIMARY))), so the gate oracle reads vm-primary/emit.pcap: 'No such file or directory', scenario error, selftest red. A rig race (load decides who is first), not a verdict: no verdict file was written. Fix in the rig: read the emitter capture of the QEMU that ran the guest (e.g. resolve it after the run from the node's -old move), or stop the old primary's node before it can re-role.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Hard-link the primary QEMU's filter-dump (vm-primary/emit.pcap) to <out>/emit-primary.pcap once the node is ready; the oracle reads the link. The inode stays with the QEMU that ran the guest across the node's -old rename and reclaim. Reproduce on master first (late-ack-any under load), then >=20 runs after.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Seen again in partition-old-primary-returns-late-ack-any (not in the e2e selftest) while fixing H-3554be84, load 77-85 with 64 burners: master binary 0/6, with the bare-ack bypass and 500 ms quiet stream 3/9 (seeds 501, 602, 604). In after-602 the old primary's supervisor logged sole-refused stale-term at +2.29 s after the fence and exited 4 (lost the lease) before the rig's sup.end(); the node re-roled. Why the after-binary reaches that exit earlier is not established (candidate: the standby's bare acks no longer delayed change when the old primary's stream sees the standby's close). The read of a moved emit.pcap is the bug either way.

Fix: fence.rs start() hard-links vm-primary/emit.pcap to <out>/emit-primary.pcap once the node is ready; the oracle reads the link. filter-dump opens its file once (net/dump.c), so the inode stays with the QEMU that ran the guest across the node's rename to -old and a later reclaim. Rejected: resolving vm-primary-old at judge time (the node keeps only one -old and reclaims older ones; matching by pid file fails once QEMU unlinks it on exit).
Also found: on master a re-roled run that did NOT error read the NEW standby QEMU's header-only (24 B) emit.pcap: the gate oracle then said FAIL unknown-frame, emitted 0 (e.g. flakeB/sib-partition-old-primary-returns-late-ack/run-501), hidden because the gate oracle is informational outside re-protection runs. With the fix those runs give gate PASS (emitted 29, run 2101).
Repro (bennu-rig scenario, 64 burners): master partition-old-primary-returns-late-ack-any 9/15 'vm-primary/emit.pcap: No such file' (load 98-116; every re-roled run). Fixed: 0/25 capture errors (16 re-roled, load 82-141), link size = first QEMU's dump in all 35 runs; late-ack 5/5 PASS, partition-old-primary-returns 5/5 PASS (load 63-82). One fixed run (seed 2003, load 127) errored on an extra reason query-failed: separate, recorded in hyp H-3431ffb8 / E-4f1c00dc. Data: scratchpad/flake182/{before-load,after-load,after-late,after-returns}/summary
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
The rig hard-links the primary QEMU's filter-dump to <out>/emit-primary.pcap at ready and judges the link, so a node that re-roles (vm-primary -> vm-primary-old) no longer leaves the oracle reading a missing file or the new standby QEMU's empty dump. Repro late-ack-any under 64 burners: master 9/15 errors (load 98-116), fixed 0/25 capture errors (16 re-roled, load 82-141) plus late-ack 5/5 and partition-old-primary-returns 5/5 PASS. Gate: just e2e exit 0, 238 s, load 33->16. Separate query-failed seen once (hyp H-3431ffb8).
<!-- SECTION:FINAL_SUMMARY:END -->
