# Run recipes inside the flake's dev shell: `nix develop -c just <recipe>`.
# Files are listed with `git ls-files`, so untracked files and submodule
# contents are never linted.

# List recipes
default:
    @just --list

# Static checks: Nix, shell, Justfile format, Rust format and clippy
lint:
    git ls-files -z '*.nix' | xargs -0 --no-run-if-empty nixfmt --check
    git ls-files -z '*.nix' | xargs -0 --no-run-if-empty deadnix --fail
    statix check .
    git ls-files -z '*.sh' | xargs -0 --no-run-if-empty shellcheck
    just --fmt --check --unstable
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Unit and single-host integration tests
test:
    cargo test --workspace --locked

# Time budget: 10 minutes. Exceeding it is a bug, not a reason to drop checks.
# The local namespace rig steps are added here by the rig journey task.
# Commit gate: lint and test, then the local namespace rig
e2e: lint test
