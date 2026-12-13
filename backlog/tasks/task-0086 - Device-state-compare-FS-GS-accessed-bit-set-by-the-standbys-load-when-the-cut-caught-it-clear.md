---
id: TASK-0086
title: >-
  Device-state compare: FS/GS accessed bit set by the standby's load when the
  cut caught it clear
status: To Do
assignee: []
created_date: '2026-12-13T21:53:14Z'
labels:
  - hardening
  - wave-4
  - parked
dependencies: []
ordinal: 86000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Seen once (target/e2e/20261213T224254-2734214/poc-c-ack-before-publication, merge 8ab86a7 of TASK-0080): dev-differs cpu/env.segs[4]/flags and segs[5]/flags 0x00c00000 (primary at the cut) vs 0x00c00100 (standby's resave after load). In every other run the primary's FS/GS already carry the accessed bit (0x00c00100). The standby's device record is CRC-32C checked against the primary's bytes, so the bit appears in the standby's KVM_SET_SREGS/GET_SREGS round trip (or QEMU's cpu load path), not in transport. Find where it is set; then either an ignore entry with a fixture (mask DESC_A on not-present FS/GS) or a fork fix, as for kvmclock (TASK-0047).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 The setter of the bit is named (KVM or QEMU, with the code path)
- [ ] #2 The compare no longer fails on it, and a fixture shows any other flag bit still fails
<!-- AC:END -->
