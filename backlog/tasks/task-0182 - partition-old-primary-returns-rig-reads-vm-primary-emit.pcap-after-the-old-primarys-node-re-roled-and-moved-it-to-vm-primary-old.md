---
id: TASK-0182
title: >-
  partition-old-primary-returns: rig reads vm-primary/emit.pcap after the old
  primary's node re-roled and moved it to vm-primary-old
status: To Do
assignee: []
created_date: '2026-12-16T08:48:41Z'
updated_date: '2026-12-16T09:26:06Z'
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

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Seen again in partition-old-primary-returns-late-ack-any (not in the e2e selftest) while fixing H-3554be84, load 77-85 with 64 burners: master binary 0/6, with the bare-ack bypass and 500 ms quiet stream 3/9 (seeds 501, 602, 604). In after-602 the old primary's supervisor logged sole-refused stale-term at +2.29 s after the fence and exited 4 (lost the lease) before the rig's sup.end(); the node re-roled. Why the after-binary reaches that exit earlier is not established (candidate: the standby's bare acks no longer delayed change when the old primary's stream sees the standby's close). The read of a moved emit.pcap is the bug either way.
<!-- SECTION:NOTES:END -->
