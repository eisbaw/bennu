---
id: TASK-0162
title: Plants compiled out of the shipping fork build
status: Done
assignee:
  - '@claude'
created_date: '2026-12-15T06:45:26Z'
updated_date: '2026-12-16T04:12:35Z'
labels:
  - safety
  - mvp
dependencies: []
priority: high
ordinal: 159000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Source: Fable 5.2 MPED review of master 186d8d2 (2026-12-15), read from code. x-plant-passthrough, plant-ahead and the global virtio_plant_drop_vq in virtio core ship in the fork; any QMP client can open the gate. Compile them behind a build flag used only by the rig's test build.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Release build has no plant QMP commands or properties (checked by a test); rig build keeps them and the plant journeys still bite
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
COMPASS review 2026-12-16 (549de2d). MVP safety item: any QMP client can open the gate. Do together with TASK-0139 (release build).

Built in 785d634 (with TASK-0139). Fork: meson option bennu_plants (default off, CONFIG_BENNU_PLANTS); x-bennu-cut and x-bennu-release take boxed argument structs (QAPI refuses 'if' on a non-boxed command's own members), the plant members and BennuCut.plant-cleared and filter-bennu's x-plant-passthrough are conditional, the C behind them #ifdef'd. Dev build and .#qemu-rig: --enable-bennu-plants; .#qemu (in .#bennu): none. Rust: cargo feature plants (default), crate::PLANTS gates every plant read so the branches go in MIR (a ForkPlants struct on the stack had kept them as dead code even under fat LTO: release-check showed planted-dev-field etc. until each read tested the constant). just release-check: 9 Rust + 5 QMP fingerprints absent from the shipping bennu and QEMU, present in target/debug/bennu-rig and build/qemu (the control); it bit once (a receiver validation message named promote-before-grant). Plant journeys still bite: e2e exit 0 at 785d634+default-run fix, the plant journeys' expected FAILs reproduced. Residual by design: the refusal texts ('--plant: this build has no plants'), the option name 'plant' in the allowed list, and Plant's Debug (log header) remain; no plant behaviour. Crash points (--crash-point) are not plants and stay in the shipping binary (they abort on a named point; refused unless asked).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Plants compiled out of the shipping build: fork option bennu_plants (QAPI conditional members), cargo feature plants + crate::PLANTS; just release-check proves absence against rig-build controls.
<!-- SECTION:FINAL_SUMMARY:END -->
