# Run recipes inside the flake's dev shell: `nix develop -c just <recipe>`.
# Files are listed with `git ls-files`, so untracked files and submodule
# contents are never linted.

# List recipes
default:
    @just --list

# Static checks: Nix, shell, Justfile format, Rust format and clippy, acceptance-commit rule
lint:
    git ls-files -z '*.nix' | xargs -0 --no-run-if-empty nixfmt --check
    git ls-files -z '*.nix' | xargs -0 --no-run-if-empty deadnix --fail
    statix check .
    git ls-files -z '*.sh' | xargs -0 --no-run-if-empty shellcheck
    just --fmt --check --unstable
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    just acceptance-commit-rule

# Not run in the nix sandbox (no commit history there; the flake sets REMUS_NIX_SANDBOX=1),
# and it says so. Any other non-empty value is an error, not a silent skip.
# No shebang: the sandbox has no /usr/bin/env.
# Reject a commit mixing acceptance/ with other paths: checks HEAD and the staged set
acceptance-commit-rule:
    @if [ "${REMUS_NIX_SANDBOX:-}" = 1 ]; then \
        echo "acceptance-commit-rule: NOT RUN: the nix sandbox has no commit history; just lint in the dev shell runs it"; \
    elif [ -n "${REMUS_NIX_SANDBOX:-}" ]; then \
        echo "acceptance-commit-rule: REMUS_NIX_SANDBOX must be 1 or unset, got '${REMUS_NIX_SANDBOX}'" >&2; \
        exit 1; \
    else \
        cargo run -q --locked -p acceptance-commit-rule -- --commit HEAD \
        && cargo run -q --locked -p acceptance-commit-rule -- --staged; \
    fi

# Unit and single-host integration tests
test:
    cargo test --workspace --locked

# Time budget: 10 minutes. Exceeding it is a bug, not a reason to drop checks.
# Needs /dev/kvm and user namespaces; fails (never skips) without them.
# Commit gate: lint and test, then the local namespace rig
e2e: lint test
    cargo build --workspace --locked
    cargo run -q --locked -p remus-rig -- selftest --out "target/e2e/$(date +%Y%m%dT%H%M%S)-$$"

# QEMU binary every recipe runs; defaults to the incremental dev build.
# For parity runs: `just qemu-nix` and QEMU_BIN=result-qemu/bin/qemu-system-x86_64.
export QEMU_BIN := env("QEMU_BIN", justfile_directory() / "build/qemu/qemu-system-x86_64")

# Fail unless the qemu submodule is checked out
qemu-check:
    #!/usr/bin/env bash
    set -euo pipefail
    status=$(git submodule status qemu)
    case "$status" in
        -*) echo "error: qemu/ submodule not initialised: run 'git -c protocol.file.allow=always submodule update --init qemu' (the URL is local, PRD pitfalls)" >&2; exit 1 ;;
        U*) echo "error: qemu/ submodule has merge conflicts: $status" >&2; exit 1 ;;
    esac

# QEMU revision for run artifacts (untracked files are not reported)
qemu-describe: qemu-check
    @git -C qemu describe --dirty --always --abbrev=12

# Incremental QEMU build in build/qemu, same flags and subprojects as .#qemu
qemu-build: qemu-check
    #!/usr/bin/env bash
    set -euo pipefail
    : "${QEMU_CONFIGURE_FLAGS:?not set: run inside 'nix develop'}"
    : "${QEMU_SUBPROJECTS:?not set: run inside 'nix develop'}"
    build=build/qemu
    mkdir -p "$build"
    # Copy only when the pinned set changes: fresh mtimes would force a rebuild.
    if [ "$(cat "$build/.subprojects" 2>/dev/null)" != "$QEMU_SUBPROJECTS" ]; then
        cp -r --no-preserve=mode "$QEMU_SUBPROJECTS"/. qemu/subprojects/
        echo "$QEMU_SUBPROJECTS" > "$build/.subprojects"
    fi
    if [ "$(cat "$build/.configure-flags" 2>/dev/null)" != "$QEMU_CONFIGURE_FLAGS" ]; then
        eval "set -- $QEMU_CONFIGURE_FLAGS"
        (cd "$build" && ../../qemu/configure "$@")
        echo "$QEMU_CONFIGURE_FLAGS" > "$build/.configure-flags"
    fi
    ninja -C "$build" qemu-system-x86_64

# Nix build of the qemu commit recorded in HEAD, linked at result-qemu
qemu-nix: qemu-check
    #!/usr/bin/env bash
    set -euo pipefail
    # Nix builds qemu/'s working tree when this repo is dirty, else the
    # commit recorded in HEAD (PRD pitfalls). Requiring them to be equal
    # makes both cases build the same source.
    recorded=$(git rev-parse HEAD:qemu)
    if [ "$(git -C qemu rev-parse HEAD)" != "$recorded" ] \
        || [ -n "$(git -C qemu status --porcelain --untracked-files=no)" ]; then
        echo "error: qemu/ differs from the commit recorded in HEAD ($recorded)." >&2
        echo "Commit in qemu/, then commit the qemu gitlink here, before a Nix build." >&2
        exit 1
    fi
    nix build .#qemu -o result-qemu
