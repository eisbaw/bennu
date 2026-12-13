---
id: TASK-0003
title: QEMU submodule built by the flake
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-13T00:35:01Z'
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
- [x] #1 nix build .#qemu succeeds in the sandbox with no network
- [x] #2 A one-line local QEMU change appears in both builds (e.g. version string); the incremental build recompiles only affected files
- [x] #3 Uninitialised submodule fails with a clear message (flake eval assert and Justfile git submodule status check); actual Nix behaviour on dirty and untracked submodule files is verified and the PRD pitfall corrected if wrong
- [x] #4 git -C qemu describe --dirty is exposed for run artifacts
- [x] #5 Pinned upstream revision, versioned machine type (pc-q35-X.Y) and named -cpu model recorded in PRD Decision 3
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Find latest stable QEMU tag upstream; add submodule (local branch remus). 2. Derivation in nix/qemu.nix: cleanSource, subprojects pre-fetched from wraps, configure flags in one list shared with just qemu-build. 3. Flake: packages.qemu, eval assert for submodule presence, devShell inputsFrom. 4. Justfile: qemu-check (submodule status), qemu-build, qemu-describe, QEMU_BIN. 5. Verify dirty/untracked behaviour, fix PRD pitfall. 6. Record pin/machine/cpu in PRD Decision 3.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: flake pins nixpkgs nixos-26.11, exposes only x86_64-linux, and asserts Nix >= 2.27 (minNix) at eval. checks.lint/test use src = self; give the QEMU derivation its own cleanSource ./qemu as planned so edits elsewhere don't rebuild QEMU. Dev shell is a plain mkShell: add inputsFrom = [ qemu ] there.

Landed: qemu/ submodule on local branch remus = upstream v11.1.4 (d82d183997549b1c62836a19621dad1cb48fbaf5) + one packaging commit dropping nested submodules (b846f4f64e). Blobless clone (filter=blob:none) works for submodule status, describe --dirty, local clones and Nix fetches. nix/qemu.nix: --without-default-features + kvm, tcg, slirp (system libslirp), pixman, replication, colo-proxy; --disable-download/--disable-werror; subprojects keycodemapdb + berkeley-softfloat-3/testfloat-3 fetched at the rev read from each .wrap (hash in nix; a wrap bump fails on the stale hash), packagefiles overlay applied by hand. Dev shell exports QEMU_CONFIGURE_FLAGS and QEMU_SUBPROJECTS for just qemu-build. Recipes: qemu-check, qemu-describe, qemu-build, qemu-nix; QEMU_BIN defaults to build/qemu/qemu-system-x86_64.

Verified Nix 2.34.8 behaviour (see PRD pitfall): Nix uses qemu/'s working tree only when a tracked file OUTSIDE qemu/ is dirty; otherwise it fetches the commit recorded in HEAD from the .gitmodules URL, silently ignoring uncommitted qemu/ edits, a moved qemu HEAD and even a staged gitlink. Hence the relative URL ./qemu (upstream lacks remus) and just qemu-nix refusing unless qemu/ is clean and at the recorded commit. Nix also recurses into nested submodules and fails if not checked out (Nix source: TODO in git.cc getAccessorFromWorkdir) -> nested gitlinks dropped on remus. Untracked and gitignored files never reach Nix.

AC evidence: AC1 nix build .#qemu ok (sandbox=true; subprojects FODs only). AC2 probe banner commit in qemu + gitlink commit: nix output and dev build both print '(remus-ac2-probe)'; dev rebuild was 4 ninja steps (qemu-version.h, vl.c, qmp-cmds-control.c, link); probe commits dropped afterwards. AC3 uninitialised: just qemu-check fails with the init command; flake assert fires for path: flake refs, but for git+file refs Nix's own fetch error ('Failed to fetch git repository .../qemu') fires first on a dirty tree, and on a clean tree Nix does not need the checkout at all. AC4 just qemu-describe. AC5 PRD Decision 3: v11.1.4, pc-q35-11.1, IvyBridge-v2 (runs with enforce under KVM on this E5-2697 v2; Haswell-v1 fails).

Gotchas: patchShebangs over the whole QEMU tree took >15 min under load; narrowed to scripts/. Flake checks now exclude qemu/ from their source (else lint would shellcheck QEMU's .sh). Local clones need git -c protocol.file.allow=always for submodule init. Follow-up: TASK-0025. Implementer error: I ran 'pkill -x nix' to stop my own build, which may also have killed other sessions' nix processes on this host.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
QEMU v11.1.4 submodule (local branch remus) built by nix/qemu.nix and by just qemu-build from one set of configure flags and Nix-fetched subprojects; QEMU_BIN contract; Nix submodule behaviour measured and the PRD pitfall rewritten (clean vs dirty parent, relative URL, nested submodules dropped); just qemu-nix guards parity builds; Decision 3 records v11.1.4, pc-q35-11.1, IvyBridge-v2. Follow-up TASK-0025.
<!-- SECTION:FINAL_SUMMARY:END -->
