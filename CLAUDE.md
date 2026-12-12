# CLAUDE.md

**Read [PRD.md](PRD.md) before doing any work in this repo.** It holds the goal,
invariants, decisions, and the development and test workflow. Then read
[TESTING.md](TESTING.md) for what counts as passing.

## Tracking work

- **Backlog** (`backlog` CLI only, never edit `backlog/` files by hand; use
  `--plain` for view/list/board) is for *tasks*: concrete work with acceptance
  criteria.
- **[`hyp`](https://github.com/eisbaw/hyp)** (`hyp/`) is for *tentative*
  material: hypotheses, unconfirmed findings, suspected bugs, WIP debugging.
  Record the hypothesis and its falsification criterion (`hyp falsify-if`)
  before acting on it; assess only with linked evidence. Spike questions are
  hyp hypotheses. Check `hyp status` when starting work.
- Promote a `hyp` entry to a backlog task only when it is confirmed and
  actionable.

## Workflow

- Dev environment: `nix develop` (flake). Run Justfile recipes inside it.
- `just e2e` (which runs lint and test first) must pass before every commit.
- QEMU is a git submodule (see PRD pitfalls on flakes and submodules). Use
  `just qemu-build` for incremental development builds.
- Acceptance tests live in `acceptance/` and change only in their own commits.
- Rust for all project code outside the QEMU patches.
