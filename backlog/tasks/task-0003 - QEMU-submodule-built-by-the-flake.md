---
id: TASK-0003
title: QEMU submodule built by the flake
status: In Progress
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-12T23:23:24Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0001
ordinal: 3000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD Decisions 3 and 5, 'Source layout'. Add QEMU as a git submodule on a project branch off a pinned upstream release. Write our own small Nix derivation (meson, ninja, glib, pixman, zlib, slirp; --target-list=x86_64-softmmu; docs/GUI off; features the spikes need: KVM, replication, COLO proxy). Pre-fetch meson subprojects (subprojects/*.wrap) with pinned Nix fetchers. src = lib.cleanSource ./qemu so non-QEMU edits don't rebuild QEMU. Add an incremental dev build (just qemu-build, out-of-tree in build/qemu, same configure flags, dev shell inputsFrom the derivation) and a QEMU_BIN contract all recipes use. Fork hosting is undecided: start from upstream with a local branch; publishing needs the owner's approval; lab gets the built closure via nix copy.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 nix build .#qemu succeeds in the sandbox with no network
- [ ] #2 A one-line local QEMU change appears in both builds (e.g. version string); the incremental build recompiles only affected files
- [ ] #3 Uninitialised submodule fails with a clear message (flake eval assert and Justfile git submodule status check); actual Nix behaviour on dirty and untracked submodule files is verified and the PRD pitfall corrected if wrong
- [ ] #4 git -C qemu describe --dirty is exposed for run artifacts
- [ ] #5 Pinned upstream revision, versioned machine type (pc-q35-X.Y) and named -cpu model recorded in PRD Decision 3
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Find latest stable QEMU tag upstream; add submodule (local branch remus). 2. Derivation in nix/qemu.nix: cleanSource, subprojects pre-fetched from wraps, configure flags in one list shared with just qemu-build. 3. Flake: packages.qemu, eval assert for submodule presence, devShell inputsFrom. 4. Justfile: qemu-check (submodule status), qemu-build, qemu-describe, QEMU_BIN. 5. Verify dirty/untracked behaviour, fix PRD pitfall. 6. Record pin/machine/cpu in PRD Decision 3.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: flake pins nixpkgs nixos-26.11, exposes only x86_64-linux, and asserts Nix >= 2.27 (minNix) at eval. checks.lint/test use src = self; give the QEMU derivation its own cleanSource ./qemu as planned so edits elsewhere don't rebuild QEMU. Dev shell is a plain mkShell: add inputsFrom = [ qemu ] there.
<!-- SECTION:NOTES:END -->
