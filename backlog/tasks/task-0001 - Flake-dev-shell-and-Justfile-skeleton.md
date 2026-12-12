---
id: TASK-0001
title: Flake dev shell and Justfile skeleton
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:02Z'
updated_date: '2026-12-12T23:19:26Z'
labels:
  - infra
  - wave-1
dependencies: []
priority: high
ordinal: 1000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Foundation for all other work (PRD Decisions 4 and 7). flake.nix/flake.lock with a dev shell containing just, backlog (pinned), hyp (flake input github:eisbaw/hyp; try nixpkgs follows, drop it if hyp's build breaks), the Rust toolchain and test tooling. QEMU build deps belong to TASK-0003. Justfile with commented recipes: lint (nixfmt/deadnix/statix, shellcheck, cargo fmt/clippy), test, and e2e which depends on lint and test. Minimum Nix version 2.27 (self.submodules) stated in the flake or README.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 nix develop -c just --list shows commented recipes lint, test, e2e; e2e runs lint and test first
- [x] #2 nix develop -c hyp --help, backlog --version and cargo --version work from the pinned flake
- [x] #3 just e2e fails with the specific planted reason when a deliberately failing check is added, then passes when it is removed
- [x] #4 shellHook prints nothing
- [x] #5 nix flake check runs lint and unit tests only
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. flake.nix with nixpkgs + hyp input (follows), devShell: just, backlog-md, hyp, rust toolchain, nixfmt/deadnix/statix/shellcheck. 2. Minimal Cargo workspace so fmt/clippy/test have a target. 3. Justfile lint/test/e2e. 4. flake checks: lint + unit tests (no e2e). 5. Demonstrate gate bites with planted failure; record. 6. Commit.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Implementation:
- nixpkgs pinned to nixos-26.11. hyp: github:eisbaw/hyp with inputs.nixpkgs.follows = nixpkgs; builds and its tests pass (hyp 0.4.0, exposed as packages.<system>.default).
- Backlog.md is NOT in nixpkgs (checked local 26.05, nixos-26.11 and nixpkgs-unstable for pkgs/by-name/ba/backlog* and MrLesk refs). Upstream ships a flake: pinned as github:MrLesk/Backlog.md/v1.57.4 (packages.<system>.default), matching the CLI already in use. Its own nixpkgs is NOT followed: its derivation pins Bun/Node runtimes against that revision. Cost: a second nixpkgs in the lock and a slow first build (hundreds of bun2nix fetches, an install check that runs qemu-user; its 'Illegal instruction' log line is the expected AVX2 negative check).
- Cargo refuses an empty workspace (both members=["crates/*"] with no match and members=[] fail), so crates/workspace-anchor is a placeholder lib with no code. Delete it when the first real crate lands.
- Min Nix 2.27 is asserted at flake eval (lib.versionAtLeast builtins.nixVersion).
- checks.lint / checks.test run the same Justfile recipes in the sandbox (single definition of each gate). Recipes list files with git ls-files; the check does git init + git add -A on src (which is exactly the tracked set). Cargo deps are vendored via rustPlatform.importCargoLock + cargoSetupHook, so adding crates.io deps needs no flake change (git deps would need outputHashes).

Verification (all via nix develop):
- AC1: just --list shows default, lint, test, e2e with comments; e2e: lint test.
- AC2: hyp --help, backlog --version (1.57.4), cargo --version (1.99.0) all exit 0 from /nix/store paths.
- AC3: planted #[test] panicking 'PLANTED-GATE-FAILURE' -> just e2e exit 101, output contains PLANTED-GATE-FAILURE and 'test result: FAILED. 0 passed; 1 failed'. Planted tracked scripts/planted.sh with unquoted $f -> just e2e exit 123 (xargs) with SC2086 reported. Both removed; just e2e exit 0. Same planted test in nix flake check -> exit 1, 'remus-test> PLANTED-GATE-FAILURE'.
- AC4: nix develop -c true prints 0 bytes on stdout (no shellHook defined).
- AC5: nix flake check exit 0, 'all checks passed!', running checks remus-lint and remus-test only.

Limitations / gotchas:
- checks use src = self, so any tracked change (incl. backlog edits) re-runs the checks; cheap today.
- e2e has no rig steps yet; the 10-minute budget is recorded in the Justfile but not enforced.
- In the flake check sandbox there is no git history (fresh git init), so history-based lint rules (acceptance-commit rule) cannot run there.
- Only x86_64-linux is exposed.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
flake.nix (nixpkgs nixos-26.11, hyp with follows, Backlog.md v1.57.4 from its upstream flake, Rust toolchain, nixfmt/deadnix/statix/shellcheck; Nix >= 2.27 asserted), Justfile (lint, test, e2e: lint test), nix flake check running the lint and test recipes in the sandbox, minimal Cargo workspace with a placeholder crate. All ACs verified; planted failures documented in notes.
<!-- SECTION:FINAL_SUMMARY:END -->
