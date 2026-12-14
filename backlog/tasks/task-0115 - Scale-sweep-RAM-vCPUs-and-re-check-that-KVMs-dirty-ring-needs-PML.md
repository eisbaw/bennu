---
id: TASK-0115
title: Scale sweep (RAM, vCPUs) and re-check that KVM's dirty ring needs PML
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T06:25:33Z'
updated_date: '2026-12-14T16:02:15Z'
labels:
  - poc
  - wave-5
  - fable-ideas
dependencies: []
ordinal: 114000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 ideas consult 2026-12-14 (unmeasured; check claims about code order against the code). All numbers are 128 MiB, 1 vCPU. Sweep RAM to 8-16 GiB and vCPUs to 4-8 on the fused path: bitmap sync and scan are O(RAM), register sync is per vCPU, the xlz4 shadow doubles RAM. Separately, Fable believes KVM's dirty ring works on write-protect faults and uses PML only as an accelerator, so the PRD's reason for not using it may be wrong. Also price write-protect faults with perf kvm stat. Risk: multi-vCPU dirty coverage is untested (PRD pitfall); correctness failures may come first, which is worth knowing too.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 fused-kv at a few RAM/vCPU points (at least 8 GiB, 4 vCPUs): pause p50 vs RAM and vCPUs in eval/comparison.md, oracle PASS or the failure recorded
- [x] #2 Boot with -accel kvm,dirty-ring-size=4096 on this host: accepted or refused, recorded; PRD premise corrected if wrong
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Machine size (RAM MiB, vCPUs, optional dirty ring) as a rig knob; SMP guest kernel; eval modifiers m<MiB>, v<N>, ring.
2. Fork cut timing (save/sync/copy) as eval-table columns.
3. Sweep fused-kv over RAM 128M..8G and vCPUs 1,2,4 (3 seeds); oracle (cross-check every cut + full RAM compare) with kv + per-vCPU writers at 8G/4v.
4. Dirty ring: boot + oracle run with dirty-ring-size=4096; correct PRD.
5. Results + verdict in eval/comparison.md.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Results (eval/comparison.md 'Scale sweep'): fused-kv pause p50 5.2-6.7 ms (128 MiB) -> 6.9-11.3 (1 GiB) -> 12.7-20.6 (4 GiB) -> 20.5-25.0 (8 GiB), 1 vCPU; 4 vCPUs add little (128 MiB: 5.9-10.2; 8 GiB: 22.1-36.6). The growth is QEMU's per-page scan of the dirty snapshot (copy-us 0.8 -> 15-18 ms); the dirty sync is 0.1 -> 1 ms. Follow-up TASK-0122. Seed cut at 8 GiB: 10 s once.
Coverage: scale-oracle-m8192-v4 x3, m128-v4, and ring at m128-v1/v4 and m8192-v4: cross-check missed none, RAM oracle equal. hyp H-9051590d supported.
Dirty ring: accepted on this host with kvm_intel pml=N (calc-dirty-rate dirty-ring mode allowed; refused under the bitmap); cut and oracle equal; PRD premise 'no PML' corrected. hyp H-f44b1d03.
Gotchas: (1) the guest kernel was uniprocessor (tinyconfig); CONFIG_SMP gives NR_CPUS=2 under tinyconfig, and SeaBIOS's MP table lists only the boot CPU under -kernel on q35: the guest needs ACPI (MADT) to see its vCPUs. The rig now checks 'bennu-guest: cpus N' against -smp. (2) The supervisor's liveness required exactly one vCPU; now sums all vCPU threads' run-queue wait. (3) Oracle harness race: the receiver was killed after 'committed E' before 'applied E'; a writing guest's large last batch then differed (192 pages) while the cross-check was silent. Fixed for oracle and tracking paths (hyp E-a9006a04). (4) oracle gpa() now maps q35's split (2 GiB low, rest at 4 GiB) for guests >= 0xb0000000 bytes.

Gate correction: with the reference guest built SMP+ACPI, e2e failed on PoC-A's device compare (apic irr[1] vector 0x30 pending on the standby; hyp E-832e49e1). The reference guest stays uniprocessor; the SMP kernel is a separate image, nix .#guest-smp / just guest-smp (nix/guest/kernel-smp.config); runs with v>1 use BENNU_GUEST=$PWD/result-guest-smp, and the rig refuses a guest whose CPU count differs from -smp. All sweep cells ran the SMP guest.

Gate: nix develop -c just e2e exit 0 (476 s, 62 checks) on the third run. Earlier runs on this branch: (a1) FAIL PoC-A x2, apic irr[1] vector 0x30 on the standby after load: caused by this branch's SMP+ACPI reference kernel; reverted to a separate guest-smp image (hyp E-832e49e1). (a2) FAIL poch-production, last heartbeat -> promoted 311 ms > 250: the witness fence took 279 ms (105 ms in a1) and the rig's own kill link cuts landed 506 ms late (194 ms in a1), load 74-88 on 48 CPUs; no code on those paths changed (hyp E-297ee2da, E-2136e4a0).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Scale sweep on the fused path: pause p50 grows about 2 ms/GiB (5.2-6.7 ms at 128 MiB to 20.5-25.0 at 8 GiB), almost all QEMU's per-page scan of the dirty snapshot (TASK-0122); 2-4 vCPUs overlap the 1-vCPU ranges. Multi-vCPU coverage: cross-check and full RAM oracle clean at 8 GiB/4 vCPUs (3 runs) and 128 MiB/4 vCPUs. KVM's dirty ring works on this PML-less host and with the fork's cut (oracle equal); PRD corrected. New: eval modifiers m<MiB>/v<N>/ring, scale-oracle scenario, SMP guest image (just guest-smp), QEMU cut split columns; fixed an oracle race (receiver killed before applying the last batch).
<!-- SECTION:FINAL_SUMMARY:END -->
