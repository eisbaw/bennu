# Run recipes inside the flake's dev shell: `nix develop -c just <recipe>`.
# Files are listed with `git ls-files`, so untracked files and submodule
# contents are never linted.

# List recipes
default:
    @just --list

# Static checks: Nix, shell, Justfile format, Rust format and clippy, acceptance-commit rule, QEMU checkpatch
lint:
    git ls-files -z '*.nix' | xargs -0 --no-run-if-empty nixfmt --check
    git ls-files -z '*.nix' | xargs -0 --no-run-if-empty deadnix --fail
    statix check .
    git ls-files -z '*.sh' | xargs -0 --no-run-if-empty shellcheck
    just --fmt --check --unstable
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings
    just acceptance-commit-rule
    just checkpatch

# Not run in the nix sandbox (no commit history there; the flake sets BENNU_NIX_SANDBOX=1),
# and it says so. Any other non-empty value is an error, not a silent skip.
# No shebang: the sandbox has no /usr/bin/env.
# Reject a commit mixing acceptance/ with other paths: checks HEAD and the staged set
acceptance-commit-rule:
    @if [ "${BENNU_NIX_SANDBOX:-}" = 1 ]; then \
        echo "acceptance-commit-rule: NOT RUN: the nix sandbox has no commit history; just lint in the dev shell runs it"; \
    elif [ -n "${BENNU_NIX_SANDBOX:-}" ]; then \
        echo "acceptance-commit-rule: BENNU_NIX_SANDBOX must be 1 or unset, got '${BENNU_NIX_SANDBOX}'" >&2; \
        exit 1; \
    else \
        cargo run -q --locked -p acceptance-commit-rule -- --commit HEAD \
        && cargo run -q --locked -p acceptance-commit-rule -- --staged; \
    fi

# QEMU checkpatch.pl (errors fail) on the fork commits of qemu/ past the pinned tag, after a
# fixture shows it bites. Signed-off-by is not judged (--no-signoff): it is the owner's
# own certification to add. Not run in the nix sandbox (qemu/ and its history are absent).
checkpatch:
    @if [ "${BENNU_NIX_SANDBOX:-}" = 1 ]; then \
        echo "checkpatch: NOT RUN: the nix sandbox has no qemu/ history; just lint in the dev shell runs it"; \
    elif [ -n "${BENNU_NIX_SANDBOX:-}" ]; then \
        echo "checkpatch: BENNU_NIX_SANDBOX must be 1 or unset, got '${BENNU_NIX_SANDBOX}'" >&2; \
        exit 1; \
    else \
        scripts/checkpatch.sh; \
    fi

# Unit and single-host integration tests
test:
    cargo test --workspace --locked

# Time budget: 480 s for the whole recipe at host load ~80 (TASK-0172); the rig run is cut
# at 10 min. Exceeding it is a bug, not a reason to drop checks: move a journey whose bite
# another covers into its recipe (parked, plants and the others below).
# Rebuilds of the guest kernel (after a nix/guest/kernel.config change) and
# of QEMU are outside the budget. `timeout` enforces it on the rig run only
# (its process group: the holders' --kill-child then ends every rig process).
# Needs /dev/kvm and user namespaces; fails (never skips) without them.
# Commit gate: test, the QEMU being committed and the guest, then the rig. Lint is
# advisory (owner: rapid R&D, PRD decision 11) and runs separately with `just lint`.
e2e: test qemu-gitlink-check qemu-bin guest
    @# The gate tests what is being committed: the dev build of qemu/ and .#guest.
    @if [ "$QEMU_BIN" != "{{ default_qemu_bin }}" ] || [ "$BENNU_GUEST" != "{{ default_guest }}" ]; then \
        echo "error: just e2e runs the default QEMU_BIN and BENNU_GUEST only (got '$QEMU_BIN', '$BENNU_GUEST'); use just guest-run for other builds" >&2; \
        exit 1; \
    fi
    cargo build --workspace --locked
    timeout --kill-after=10s 10m cargo run -q --locked -p bennu-rig -- selftest --out "target/e2e/$(date +%Y%m%dT%H%M%S)-$$" \
        || { st=$?; [ "$st" -ne 124 ] || echo "error: the rig run exceeded the 10 min e2e budget" >&2; exit "$st"; }

# Shipping package (.#bennu, linked at result-bennu): no plant fingerprint in its bennu or
# QEMU while the rig builds have them all, and its systemd units pass systemd-analyze verify
release-check: qemu-bin
    nix build .#bennu -o result-bennu
    cargo build --locked -p bennu-rig --bin bennu-rig
    scripts/release-check.sh result-bennu target/debug/bennu-rig build/qemu/qemu-system-x86_64

# The shipping units under systemd in a NixOS VM (nix/units-test.nix): both start, a
# kill -9 of each is restarted, the witness reads its lease back
units-test:
    nix build .#units-test -L -o result-units-test

# Re-judge a run from its artifact directory alone (e.g. target/e2e/<run>/unprotected);
# exit 0 if the recorded verdict is reproduced byte for byte
replay dir:
    cd "{{ invocation_directory() }}" && cargo run -q --locked --manifest-path "{{ justfile_directory() }}/Cargo.toml" -p bennu-harness -- replay --run "{{ dir }}"

# QEMU binary every recipe runs; defaults to the incremental dev build.
# For parity runs: `just qemu-nix` and QEMU_BIN=result-qemu/bin/qemu-system-x86_64.
export QEMU_BIN := env("QEMU_BIN", default_qemu_bin)
default_qemu_bin := justfile_directory() / "build/qemu/qemu-system-x86_64"

# Guest image every VM boots; `just guest` builds it.
export BENNU_GUEST := env("BENNU_GUEST", default_guest)
default_guest := justfile_directory() / "result-guest"

# Build QEMU_BIN if it is the default dev build (bennu-rig validates whatever it is)
qemu-bin:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "$QEMU_BIN" = "{{ default_qemu_bin }}" ]; then just qemu-build; fi

# Start the pinned machine under KVM with QEMU_BIN, check KVM and no block devices
qemu-smoke: qemu-bin
    cargo run -q --locked -p bennu-rig -- qemu-smoke

# Fail unless qemu/ is at the gitlink being committed and has no tracked edits
qemu-gitlink-check: qemu-check
    #!/usr/bin/env bash
    set -euo pipefail
    # The index, not HEAD: the gate tests the QEMU this commit records.
    staged=$(git rev-parse :qemu)
    checked_out=$(git -C qemu rev-parse HEAD)
    if [ "$checked_out" != "$staged" ]; then
        echo "error: qemu/ is at $checked_out, the staged gitlink records $staged." >&2
        echo "Stage the qemu/ commit (git add qemu) or check out the recorded one." >&2
        exit 1
    fi
    if [ -n "$(git -C qemu status --porcelain --untracked-files=no)" ]; then
        echo "error: qemu/ has uncommitted tracked changes; commit them in qemu/ first." >&2
        exit 1
    fi

# Nix build of the RAM-only reference guest (kernel + initramfs), linked at result-guest
guest:
    nix build .#guest -o result-guest

# The same guest with an SMP kernel, linked at result-guest-smp; for runs with
# several vCPUs (eval -v<N>, scale-oracle): BENNU_GUEST=$PWD/result-guest-smp
guest-smp:
    nix build .#guest-smp -o result-guest-smp

# Boot the reference guest under KVM in the rig, run transactions and the exact ID check
guest-run: qemu-smoke guest
    cargo build --workspace --locked
    cargo run -q --locked -p bennu-rig -- scenario guest --out "target/guest/$(date +%Y%m%dT%H%M%S)-$$"

# Fail unless the qemu submodule is checked out
qemu-check:
    #!/usr/bin/env bash
    set -euo pipefail
    status=$(git submodule status qemu)
    case "$status" in
        -*) echo "error: qemu/ submodule not initialised: run 'git submodule update --init qemu' (fetches the fork from qemu-bennu.git beside origin)" >&2; exit 1 ;;
        U*) echo "error: qemu/ submodule has merge conflicts: $status" >&2; exit 1 ;;
    esac

# Describe the qemu/ source tree, not the binary in use (run artifacts record that)
qemu-describe: qemu-check
    @git -C qemu describe --dirty --always --abbrev=12

# Incremental QEMU build in build/qemu, same flags and subprojects as .#qemu-rig (plants on)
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

# Nix build of the qemu commit recorded in HEAD with the rig's plants (.#qemu-rig, parity with
# the dev build), linked at result-qemu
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
    nix build .#qemu-rig -o result-qemu

# PoC-A soak: SCENARIO (poc or poc-early-release) for seeds FIRST..FIRST+N-1,
# one run at a time; counts runs that gave their acceptance/journey.expected
# verdict, then prints the measurement tables (bennu-rig poc-report)
poc-soak n="20" scenario="poc" first="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/poc-soak/$(date +%Y%m%dT%H%M%S)-$$-{{ scenario }}"
    mkdir -p "$dir"
    ok=0
    bad=0
    for seed in $(seq {{ first }} $(({{ first }} + {{ n }} - 1))); do
        if cargo run -q --locked -p bennu-rig -- scenario {{ scenario }} --out "$dir/$seed" --seed "$seed" >"$dir/$seed.log" 2>&1; then
            ok=$((ok + 1))
        else
            bad=$((bad + 1))
            echo "seed $seed: not as expected, see $dir/$seed.log" >&2
        fi
    done
    echo "{{ scenario }}: $ok of {{ n }} runs as expected, $bad not; runs in $dir"
    runs=$(for d in "$dir"/*/; do [ -f "$d/poc" ] && echo "$d"; done)
    # shellcheck disable=SC2086
    cargo run -q --locked -p bennu-rig -- poc-report $runs | tee "$dir/report"
    [ "$bad" -eq 0 ]

# Netlink gate driver against a real sch_plug, and netem changes against tc, in a throwaway user
# and network namespace (no IPv6 on `up`: its link-up chatter would land in the plug)
netlink-check:
    unshare --user --map-root-user --net -- sh -c 'ip link add dev up type dummy && echo 1 > /proc/sys/net/ipv6/conf/up/disable_ipv6 && ip link set dev up up && ip addr add 10.9.9.1/24 dev up && tc qdisc add dev up root plug limit 100000 && cargo test -q --locked -p bennu-rig --lib -- --ignored netlink::live netem::live'

# PoC-D cut-policy measurements: every policy x workload cell (and the
# tc-driven gate as a baseline) for seeds FIRST..FIRST+N-1, cells
# interleaved per seed so host load spreads over all of them; prints
# bennu-rig policy-report and keeps it with the runs
poc-policies n="3" first="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/poc-policies/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for seed in $(seq {{ first }} $(({{ first }} + {{ n }} - 1))); do
        for s in measure-{periodic,sense,idle,output}-{idle,txn,writer} measure-{periodic,output}-txn-tc; do
            if ! target/debug/bennu-rig scenario "$s" --out "$dir/$s-$seed" --seed "$seed" >"$dir/$s-$seed.log" 2>&1; then
                bad=$((bad + 1))
                echo "$s seed $seed failed, see $dir/$s-$seed.log" >&2
            fi
        done
    done
    runs=$(for d in "$dir"/*/; do [ -f "$d/measure" ] && echo "$d"; done)
    # shellcheck disable=SC2086
    target/debug/bennu-rig policy-report $runs | tee "$dir/report"
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# First reply after a silence: silence-<plain|bg>-<none|walk|set>-<T>s
# for each T (seconds) in TS and seeds FIRST..FIRST+N-1, cells interleaved per
# seed so host load spreads over all of them; prints bennu-rig silence-report
# and keeps it with the runs
poc-silence n="3" first="1" ts="1 4 16": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/poc-silence/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for seed in $(seq {{ first }} $(({{ first }} + {{ n }} - 1))); do
        for t in {{ ts }}; do
            for s in silence-{plain,bg}-{none,walk,set}-"${t}s"; do
                if ! target/debug/bennu-rig scenario "$s" --out "$dir/$s-$seed" --seed "$seed" >"$dir/$s-$seed.log" 2>&1; then
                    bad=$((bad + 1))
                    echo "$s seed $seed failed, see $dir/$s-$seed.log" >&2
                fi
            done
        done
    done
    runs=$(for d in "$dir"/*/; do [ -f "$d/measure" ] && echo "$d"; done)
    # shellcheck disable=SC2086
    target/debug/bennu-rig silence-report $runs | tee "$dir/report"
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# Crash-point sweep (acceptance/crashpoint.expected): every crash-* scenario for
# seeds FIRST..FIRST+N-1, one run at a time; prints each run's summary line
# (point, expected and activated generation, outcome) and checker verdict
crash-sweep n="3" first="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/crash-sweep/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for seed in $(seq {{ first }} $(({{ first }} + {{ n }} - 1))); do
        for s in crash-{mid-cut,mid-transfer,after-commit,after-ack,mid-apply,mid-apply-no-redo,unreached,ack-before-commit,mid-preship,mid-preship-apply-early}; do
            if ! target/debug/bennu-rig scenario "$s" --out "$dir/$s-$seed" --seed "$seed" >"$dir/$s-$seed.log" 2>&1; then
                bad=$((bad + 1))
                echo "$s seed $seed: not as expected, see $dir/$s-$seed.log" >&2
            fi
        done
    done
    for r in "$dir"/*/; do
        summary=$(sed -n 's/^summary //p' "$r/crashpoint" 2>/dev/null || true)
        verdict=$(sed -n 's/^verdict //p' "$r/verdict" 2>/dev/null || true)
        echo "$(basename "$r") ${summary:-no-summary} verdict ${verdict:-none}"
    done | tee "$dir/report"
    echo "runs in $dir; $bad not as expected"
    [ "$bad" -eq 0 ]

# What each guest workload does to guest RAM (TASK-0087): dirty rate, hot set and
# bytes changed per changed page, sampled from the RAM file every 100 ms for 10 s
guest-profile: qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/guest-profile/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    for w in idle writer kv; do
        target/debug/bennu-rig scenario "profile-$w" --out "$dir/$w" >"$dir/$w.log" 2>&1
        cat "$dir/$w/profile"
    done
    echo "runs in $dir"

# Candidate comparison (TASK-0088): eval-<cell> for each of CELLS (<candidate>-<workload>[-rto5],
# see poc::parse_eval), seeds FIRST..FIRST+N-1, cells interleaved per seed; prints one
# markdown table (bennu-rig eval-report) headed by the commit and host load
eval-table n="3" first="1" cells="fused-txn fused-kv pocj-txn pocj-kv": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/eval/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    load_before=$(cut -d' ' -f1-3 /proc/loadavg)
    bad=0
    for seed in $(seq {{ first }} $(({{ first }} + {{ n }} - 1))); do
        for c in {{ cells }}; do
            s="eval-$c"
            if ! target/debug/bennu-rig scenario "$s" --out "$dir/$s-$seed" --seed "$seed" >"$dir/$s-$seed.log" 2>&1; then
                bad=$((bad + 1))
                echo "$s seed $seed failed, see $dir/$s-$seed.log" >&2
            fi
        done
    done
    runs=$(for d in "$dir"/*/; do [ -f "$d/measure" ] && echo "$d"; done)
    {
        echo "# Candidate comparison"
        echo
        echo "Commit $(git rev-parse --short=12 HEAD)$(git diff --quiet HEAD -- crates qemu || echo ' (dirty)'), qemu $(git -C qemu rev-parse --short=12 HEAD);"
        echo "host load (1/5/15 min) $load_before before, $(cut -d' ' -f1-3 /proc/loadavg) after, $(nproc) CPUs;"
        echo "seeds {{ first }}..$(({{ first }} + {{ n }} - 1)), $bad runs failed. Ranges are min..max over the runs (one value: within 5%)."
        echo
        # shellcheck disable=SC2086
        target/debug/bennu-rig eval-report $runs | sed -n '/^| candidate/,$p'
    } | tee "$dir/table.md"
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# Guest throughput (TASK-0184): each guest benchmark (cpu, mem<MiB>[-m<MiB>]) unprotected
# (bench-<w>) and protected under each policy of POLICIES with no client (measure-<p>-<w>),
# N runs, interleaved; prints the unprotected rates and the policy-report table (work/s host)
bench-table n="3" works="cpu mem64 mem512-m1024 mem2048-m3072" policies="bg periodic": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/bench/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    load_before=$(cut -d' ' -f1-3 /proc/loadavg)
    bad=0
    for r in $(seq 1 {{ n }}); do
        for w in {{ works }}; do
            for s in "bench-$w" $(for p in {{ policies }}; do echo "measure-$p-$w"; done); do
                if ! target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed "$r" >"$dir/$s-r$r.log" 2>&1; then
                    bad=$((bad + 1))
                    echo "$s run $r failed, see $dir/$s-r$r.log" >&2
                fi
            done
        done
    done
    {
        echo "Commit $(git rev-parse --short=12 HEAD)$(git diff --quiet HEAD -- crates qemu || echo ' (dirty)'), qemu $(git -C qemu rev-parse --short=12 HEAD);"
        echo "host load (1/5/15 min) $load_before before, $(cut -d' ' -f1-3 /proc/loadavg) after, $(nproc) CPUs; $bad runs failed."
        echo
        echo "unprotected work/s host:"
        for w in {{ works }}; do
            echo "$w $(cat "$dir"/bench-"$w"-r*/bench 2>/dev/null | sed -n 's/^work-per-s-host //p' | tr '\n' ' ')"
        done
        echo
        runs=$(for d in "$dir"/measure-*/; do [ -f "$d/measure" ] && echo "$d"; done)
        # shellcheck disable=SC2086
        target/debug/bennu-rig policy-report $runs | sed -n '/^# Ranges/,$p'
    } | tee "$dir/table.md"
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# PoC-I (TASK-0078), outside the e2e budget: point-in-time restore from the archive log
# (poci-pitr) and its planted wrong squash order, which the oracle must name by guest address
poci: qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/poci/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for s in poci-pitr poci-pitr-wrong-squash; do
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s" >"$dir/$s.log" 2>&1; then
            echo "$s: $(sed -n 's/^outcome //p' "$dir/$s/pitr"), as expected"
        else
            bad=$((bad + 1))
            echo "$s: not as expected, see $dir/$s.log" >&2
        fi
    done
    echo "runs in $dir; $bad not as expected"
    [ "$bad" -eq 0 ]

# PoC-G (TASK-0076), parked as dominated and outside the e2e budget (TASK-0105): two batches in
# flight at the kill (PASS) and the planted release of E+1 on the ack of E (FAIL missing-id),
# each run asserting its expected verdict, then re-judged from its directory alone
pocg seed="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/pocg/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for s in pocg-inflight pocg-release-next; do
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s" --seed {{ seed }} >"$dir/$s.log" 2>&1 \
            && target/debug/bennu-harness replay --run "$dir/$s" | grep -q '^replay reproduced '; then
            echo "$s: as expected, replay reproduced"
        else
            bad=$((bad + 1))
            echo "$s: not as expected, see $dir/$s.log" >&2
        fi
    done
    echo "runs in $dir; $bad not as expected"
    [ "$bad" -eq 0 ]

# TASK-0061, outside the e2e budget: the egress queue bounded by tail drop. A stalled standby
# under kv plus a UDP stream; held bytes stay under the bound, the frames missing at the switch
# equal the counted drops, the guest's TCP recovers (timed, in <run>/taildrop); and the planted
# unbounded filter, which the held-bytes check names. Each run asserts its expected verdicts.
taildrop seed="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/taildrop/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for s in poc-taildrop poc-taildrop-unbounded; do
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s" --seed {{ seed }} >"$dir/$s.log" 2>&1; then
            echo "$s: as expected: $(grep -E '^(max-held-bytes|recovery-ms) ' "$dir/$s/taildrop" | tr '\n' ' ')"
        else
            bad=$((bad + 1))
            echo "$s: not as expected, see $dir/$s.log" >&2
        fi
    done
    echo "runs in $dir; $bad not as expected"
    [ "$bad" -eq 0 ]

# Outside the e2e budget (about 30 s: the client waits out its reply timeout): the
# planted virtio save that leaves out the TX queue on (x-bennu-cut plant-drop-vq) must fail the
# journey (reply-timeout, query-failed) and the device compare must name virtio-net (the clean
# round trip is every e2e journey's device compare)
virtio-save seed="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/virtio-save/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for s in poc-c-drop-vq; do
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s" --seed {{ seed }} >"$dir/$s.log" 2>&1; then
            echo "$s: as expected: $(grep -E '(checker says|device-state compare names)' "$dir/$s.log" | tr '\n' ' ')"
        else
            bad=$((bad + 1))
            echo "$s: not as expected, see $dir/$s.log" >&2
        fi
    done
    echo "runs in $dir; $bad not as expected"
    [ "$bad" -eq 0 ]

# TASK-0072 and TASK-0112, outside the e2e budget (e2e runs fence-freeze-qemu only): a hung
# QEMU and a hung supervisor on a live primary (SIGSTOP on ack K, links up), each failing over
# through the witness; and a supervisor stall whose claims the probe refuses, then the PoC-J
# isolate (the standby applied on and promotes a newer batch). Each run asserts its expected
# verdict, then is re-judged from its directory alone
freeze seed="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/freeze/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for s in fence-freeze-qemu fence-freeze-supervisor pocj-refused-isolate; do
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s" --seed {{ seed }} >"$dir/$s.log" 2>&1 \
            && target/debug/bennu-harness replay --run "$dir/$s" | grep -q '^replay reproduced '; then
            echo "$s: as expected, replay reproduced; $(tr '\n' ' ' 2>/dev/null <"$dir/$s/freeze-timing")"
        else
            bad=$((bad + 1))
            echo "$s: not as expected, see $dir/$s.log" >&2
        fi
    done
    echo "runs in $dir; $bad not as expected"
    [ "$bad" -eq 0 ]

# TASK-0116, outside the e2e budget (e2e runs rejoin-delta): after a PoC-J isolate, the fenced
# old primary rejoins as the new primary's standby, by delta and by a full live seed, then a
# second failover onto the rejoined old primary (client resumes, no acknowledged ID missing).
# Each run also checks the falsifier (old RAM vs the promoted generation within the dirty set)
rejoin seed="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/rejoin/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for s in rejoin-delta rejoin-full rejoin-delta-failover; do
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s" --seed {{ seed }} >"$dir/$s.log" 2>&1; then
            echo "$s: ok: $(grep -hE '^(reprotected-ms|seed-bytes|missing|kill-to-next)' "$dir/$s/rejoin/result" "$dir/$s/rejoin/second-failover" 2>/dev/null | tr '\n' ' ')"
        else
            bad=$((bad + 1))
            echo "$s: failed, see $dir/$s.log" >&2
        fi
    done
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0128, outside the e2e budget: network weather on the replication link (weather.rs). Every
# weather-* scenario N times (ride-out, failover, the primary killed during the condition, and
# the release-on-send plant), each asserting its acceptance/journey.expected verdict; then the
# impact table (bennu-rig weather-report). One kernel and one CPU pool: protocol and timing, not NICs
weather n="3" seed="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/weather/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    steady="clear rate-10m rate-100m rate-1g rate-10g jitter loss-0.1 loss-1 loss-5 burst reorder oneway-loss wan-loss"
    cells=""
    for w in $steady burst-data outage-20 outage-50 outage-80 outage-200 outage-2000 flap; do cells="$cells weather-$w"; done
    for w in $steady; do cells="$cells weather-$w-kill"; done
    cells="$cells weather-loss-5-kill-release-on-send weather-wan-loss-kill-release-on-send"
    bad=0
    for r in $(seq 1 {{ n }}); do
        for s in $cells; do
            if ! target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed {{ seed }} >"$dir/$s-r$r.log" 2>&1; then
                bad=$((bad + 1))
                echo "$s run $r: not as declared, see $dir/$s-r$r.log" >&2
            fi
        done
    done
    runs=$(for d in "$dir"/*/; do [ -f "$d/verdict" ] && [ -f "$d/weather" ] && echo "$d"; done)
    # shellcheck disable=SC2086
    target/debug/bennu-rig weather-report $runs | tee "$dir/table.md"
    echo "runs in $dir; $bad not as declared"
    [ "$bad" -eq 0 ]

# TASK-0128, the short weather check (about 30 s): a 20 ms outage and 1 % loss ridden out, each
# asserting its declared verdict
weather-short seed="1": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/weather/$(date +%Y%m%dT%H%M%S)-$$-short"
    mkdir -p "$dir"
    for s in weather-outage-20 weather-loss-1; do
        target/debug/bennu-rig scenario "$s" --out "$dir/$s-r1" --seed {{ seed }} >"$dir/$s.log" 2>&1 \
            || { echo "$s: not as declared, see $dir/$s.log" >&2; exit 1; }
        echo "$s: $(sed -n 's/^verdict //p' "$dir/$s-r1/verdict")"
    done

# TASK-0134/0138/0093, outside the e2e budget: re-protection, N runs each. The re-seed oracles (a
# new standby and supervisor on a primary QEMU that already cut: clean, last pass skipped, restart
# left out), each asserting its acceptance/oracle.expected outcome; reprotect-cycles (three standby
# losses re-protected by the nodes, then a failover), reprotect-witness-return (the standby cut off
# while the witness is unreachable) and the stale-hello plant, each asserting its verdict and checks;
# then the per-cycle timing rows (`reprotect` files); failover-cycles (three failovers, each old
# primary back as standby and re-protected by the nodes, one checker run per kill) and its plant
# (the returning node starts as primary against the lease: FAIL promoted-before-kill), with the
# per-round timing (`failover-cycles` files); failover-cycles-5 (ten role changes, then each node
# must hold at most one store, one old VM directory and ROLE_DIRS_KEPT role directories: `dirs`);
# failover-cycles-supervisor (each round kills the primary's supervisor: the node ends, restarts as
# its unit would and comes back a standby, TASK-0139)
reprotect n="3": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/reprotect/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for r in $(seq 1 {{ n }}); do
        for s in poc-c-reseed-oracle poc-c-reseed-skip-pass poc-c-reseed-no-restart reprotect-cycles reprotect-witness-return reprotect-stale-hello failover-cycles failover-cycles-5 failover-cycles-ignore-lease failover-cycles-supervisor; do
            if target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed "$r" >"$dir/$s-r$r.log" 2>&1; then
                echo "$s run $r: $(grep -hE '^(outcome|verdict)' "$dir/$s-r$r/oracle" "$dir/$s-r$r/verdict" 2>/dev/null | tr '\n' ' ')"
            else
                bad=$((bad + 1))
                echo "$s run $r: failed, see $dir/$s-r$r.log" >&2
            fi
        done
    done
    grep '^cycle ' "$dir"/reprotect-*/reprotect || true
    grep '^round ' "$dir"/failover-cycles-r*/failover-cycles || true
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0157, outside the e2e budget (e2e runs fence-receiver-killed): a lost standby, N runs each.
# Its power pulled (fence-standby-killed: silence, the primary goes sole after --unprotected-after);
# its receiver killed with links up (fence-receiver-killed: a FIN or RST, sole at once) and the
# planted supervisor that ends on that stream error (FAIL reply-timeout); reprotect-receiver-killed
# (a receiver killed mid-run, the returning standby's receiver killed in its live seed, re-protected,
# then a failover). Each asserts its verdict; then the per-cycle timing rows
standby-lost n="3": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/standby-lost/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for r in $(seq 1 {{ n }}); do
        for s in fence-standby-killed fence-receiver-killed fence-receiver-killed-exit reprotect-receiver-killed; do
            if target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed "$r" >"$dir/$s-r$r.log" 2>&1; then
                echo "$s run $r: $(grep -h '^verdict' "$dir/$s-r$r/verdict")"
            else
                bad=$((bad + 1))
                echo "$s run $r: failed, see $dir/$s-r$r.log" >&2
            fi
        done
    done
    grep '^cycle ' "$dir"/reprotect-*/reprotect || true
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0158, outside the e2e budget (e2e runs partition-old-primary-returns once): the fenced old
# primary returning, N runs; then the late-ack pair 3 runs each: its links restored before a
# delayed ack arrives, the lease read before the release (PASS) and the planted release on any ack
# (FAIL two-emitters). Each asserts its verdict
old-primary-returns n="10": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/old-primary-returns/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    run() {
        if target/debug/bennu-rig scenario "$1" --out "$dir/$1-r$2" --seed "$2" >"$dir/$1-r$2.log" 2>&1; then
            echo "$1 run $2: $(grep -h '^verdict' "$dir/$1-r$2/verdict")"
        else
            bad=$((bad + 1))
            echo "$1 run $2: failed, see $dir/$1-r$2.log" >&2
        fi
    }
    for r in $(seq 1 {{ n }}); do run partition-old-primary-returns "$r"; done
    for r in 1 2 3; do
        run partition-old-primary-returns-late-ack "$r"
        run partition-old-primary-returns-late-ack-any "$r"
    done
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0045/0056, outside the e2e budget (e2e runs poc-c-reboot-protected): guest reboots, N runs
# each. poc-c-reboot (the promoted guest reboots from the shipped ROMs), poc-c-reboot-protected (the
# protected primary's guest reboots, its cuts ship the rewritten non-shared blocks again, failover,
# blocks compare, the promoted guest reboots) and its plant poc-c-reship-rom-byte (a byte flipped in
# the re-shipped blocks: the blocks compare must name it)
reboot n="3": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/reboot/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for r in $(seq 1 {{ n }}); do
        for s in poc-c-reboot poc-c-reboot-protected poc-c-reship-rom-byte; do
            if target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed "$r" >"$dir/$s-r$r.log" 2>&1; then
                echo "$s run $r: $(sed -n 's/^verdict //p' "$dir/$s-r$r/verdict") $(grep -h 'reshipped-blocks\|rom-differs' "$dir/$s-r$r.log" | tr '\n' ' ')"
            else
                bad=$((bad + 1))
                echo "$s run $r: failed, see $dir/$s-r$r.log" >&2
            fi
        done
    done
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0164, outside the e2e budget: the nodes' log file systems filled mid-run, N runs each.
# node-log-full (the nodes' default bounded logs: the supervisor and the receiver report the failed
# writes and serve on; failover PASS) and its red control node-log-full-complete (logs complete:
# the supervisor ends on the full file system, the gate holds, the client stalls)
log-full n="3": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/log-full/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for r in $(seq 1 {{ n }}); do
        for s in node-log-full node-log-full-complete; do
            if target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed "$r" >"$dir/$s-r$r.log" 2>&1; then
                echo "$s run $r: $(grep -h 'bounded logs:\|complete logs:' "$dir/$s-r$r.log" | cut -c1-160)"
            else
                bad=$((bad + 1))
                echo "$s run $r: failed, see $dir/$s-r$r.log" >&2
            fi
        done
    done
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0165, outside the e2e budget: a silent TCP connection to the witness open at the kill, N
# runs; each must PASS with kill -> promoted within 500 ms (the serial witness took about 1 s)
witness-silent n="3": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/witness-silent/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for r in $(seq 1 {{ n }}); do
        s=witness-silent-client
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed "$r" >"$dir/$s-r$r.log" 2>&1; then
            echo "$s run $r: $(head -1 "$dir/$s-r$r/silent-client")"
        else
            bad=$((bad + 1))
            echo "$s run $r: failed, see $dir/$s-r$r.log" >&2
        fi
    done
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0136 AC2, outside the e2e budget: a replication-only partition with both nodes and the
# witness up (partition-repl-cut), N runs: each must PASS with one term change, the primary sole
# holder; then 3 runs each of the fenced old primary returning (PASS) and its plant, the primary
# opening its gate without the witness's grant (FAIL two-emitters). Each asserts its verdict
repl-partition n="10": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/repl-partition/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    run() {
        if target/debug/bennu-rig scenario "$1" --out "$dir/$1-r$2" --seed "$2" >"$dir/$1-r$2.log" 2>&1; then
            echo "$1 run $2: $(grep -h '^verdict' "$dir/$1-r$2/verdict"); last lease $(grep ' lease ' "$dir/$1-r$2/rig.log" | tail -1 | cut -d' ' -f3-)"
        else
            bad=$((bad + 1))
            echo "$1 run $2: failed, see $dir/$1-r$2.log" >&2
        fi
    }
    for r in $(seq 1 {{ n }}); do run partition-repl-cut "$r"; done
    for r in 1 2 3; do
        run partition-old-primary-returns "$r"
        run partition-old-primary-returns-open-without-grant "$r"
    done
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0169, outside the e2e budget (e2e runs fence-self-check once): a failed self-check on a primary
# serving under the witness, N runs each. fence-self-check (the trigger blinded on ack K, the stall
# watchdog fires: the primary degrades to unprotected through the witness, reports, serves on:
# PASS) and its red control fence-self-check-never (it ends holding as before; its node ends and
# the standby takes over: FAIL). Each asserts its verdict
self-check n="3": qemu-bin guest
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/self-check/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for r in $(seq 1 {{ n }}); do
        for s in fence-self-check fence-self-check-never; do
            if target/debug/bennu-rig scenario "$s" --out "$dir/$s-r$r" --seed "$r" >"$dir/$s-r$r.log" 2>&1; then
                echo "$s run $r: $(grep -h '^verdict' "$dir/$s-r$r/verdict") $(grep -h 'degraded and reported' "$dir/$s-r$r.log" | cut -c1-120)"
            else
                bad=$((bad + 1))
                echo "$s run $r: failed, see $dir/$s-r$r.log" >&2
            fi
        done
    done
    echo "runs in $dir; $bad failed"
    [ "$bad" -eq 0 ]

# TASK-0172, outside the e2e budget: journeys of parked or opt-in PoC paths, moved out of e2e
# (shipping path: PoC-C cuts, the queue, raw pages). PoC-A full checkpoints (poc, its early
# release), PoC-A2 delta batches (journey, kill mid-ship, oracle, dropped page), PoC-H xlz4 pages
# (oracle, wrong XOR base, under the kv writer). Each asserts its expected outcome; journeys with
# a verdict are then re-judged from their directories alone
parked seed="1": qemu-bin guest
    just _expected parked {{ seed }} poc poc-early-release poc-a2 poc-a2-kill-mid-ship poc-a2-oracle poc-a2-drop-page poch-oracle poch-xor-base poch-production

# TASK-0172, outside the e2e budget: plants whose safety class e2e bites with another plant.
# poc-c-ack-before-publication (e2e: crash-ack-before-commit) and poc-e-release-ahead (e2e:
# silence-bg-none-2s-release-ahead, poc-e-queue-passthrough), partition-false-qemu-gone (a false
# QEMU-gone notice; e2e: fence-grant-before-fence bites the fence it relies on). Each asserts its expected verdict,
# then is re-judged from its directory alone
plants seed="1": qemu-bin guest
    just _expected plants {{ seed }} poc-c-ack-before-publication poc-e-release-ahead partition-false-qemu-gone

# Run each scenario once in target/<kind>/<stamp>/ with SEED, assert its expected outcome and
# re-judge any verdict from its directory alone; exit 1 naming each that did not
_expected kind seed +scenarios:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --workspace --locked
    dir="target/{{ kind }}/$(date +%Y%m%dT%H%M%S)-$$"
    mkdir -p "$dir"
    bad=0
    for s in {{ scenarios }}; do
        if target/debug/bennu-rig scenario "$s" --out "$dir/$s" --seed {{ seed }} >"$dir/$s.log" 2>&1 \
            && { [ ! -f "$dir/$s/verdict" ] || target/debug/bennu-harness replay --run "$dir/$s" | grep -q '^replay reproduced '; }; then
            echo "$s: as expected $(sed -n 's/^verdict //p' "$dir/$s/verdict" 2>/dev/null)"
        else
            bad=$((bad + 1))
            echo "$s: not as expected, see $dir/$s.log" >&2
        fi
    done
    echo "runs in $dir; $bad not as expected"
    [ "$bad" -eq 0 ]
