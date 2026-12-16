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
- `just e2e` (which runs `just test` first; `just lint` is advisory) must pass before every commit.
- QEMU is a git submodule (see PRD pitfalls on flakes and submodules). Use
  `just qemu-build` for incremental development builds.
- The fork is `qemu-bennu.git` beside this repo's origin (`.gitmodules`
  URL `../qemu-bennu.git`). Push a fork commit to qemu-bennu before this
  repo records it in the gitlink: a clean checkout fetches the recorded
  commit from there and fails without it.
- The system is called Bennu. The local checkout directory stays
  `~/topics/remus` on purpose (agent session paths hang off it); "Remus"
  elsewhere is only the PRD's citation of the Xen paper.
- Acceptance tests live in `acceptance/` and change only in their own commits.
- Rust for all project code outside the QEMU patches.
