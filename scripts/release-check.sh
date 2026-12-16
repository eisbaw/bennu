#!/usr/bin/env bash
# The shipping package has no plants (TASK-0162): every plant fingerprint
# (a `planted-*` log word, a plant's name on the command line or in a node
# config, a QMP plant argument or property) is absent from the shipping
# `bennu` and QEMU, and present in the rig's builds of the same sources, so
# the check bites. Then the package's systemd units pass systemd-analyze
# verify. Run from the repo root (`just release-check`).
#
# usage: release-check.sh PACKAGE RIG_BENNU RIG_QEMU
set -euo pipefail

pkg=$1 rig_bennu=$2 rig_qemu=$3

# Every plant that acts logs a `planted-` word or passes a QMP plant
# argument; the names are what turns one on.
rust_words=(planted- early-release ack-before-publication promote-before-grant fresh-boot
    grant-before-fence grant-on-claim ignore-lease release-on-send false-qemu-gone
    false-uplink-down same-epoch-switch)
qemu_words=(plant-ahead plant-clear-page plant-fail-after-clear plant-drop-vq
    x-plant-passthrough x-plant-same-epoch)

fail=0
# absent|present FILE WORD...: each WORD must be absent from (present in) FILE.
expect() {
    local want=$1 file=$2 w
    shift 2
    for w in "$@"; do
        if grep -aqF -- "$w" "$file"; then
            [ "$want" = present ] || { echo "release-check: '$w' found in $file" >&2; fail=1; }
        else
            [ "$want" = absent ] || { echo "release-check: '$w' missing from $file (the check would be blind)" >&2; fail=1; }
        fi
    done
}

ship_bennu=$(readlink -f "$pkg/bin/bennu")
ship_qemu=$(readlink -f "$pkg/bin/qemu-system-x86_64")
expect absent "$ship_bennu" "${rust_words[@]}" "${qemu_words[@]}"
expect absent "$ship_qemu" "${qemu_words[@]}"
expect present "$rig_bennu" "${rust_words[@]}" "${qemu_words[@]}"
expect present "$rig_qemu" "${qemu_words[@]}"

# The shipping binary refuses a plant by name, before anything starts.
if out=$("$ship_bennu" supervise --plant early-release 2>&1); then
    echo "release-check: bennu supervise --plant early-release was accepted" >&2
    fail=1
elif ! grep -qF 'this build has no plants' <<<"$out"; then
    echo "release-check: bennu refused --plant for another reason: $out" >&2
    fail=1
fi

units=("$pkg"/lib/systemd/system/*.service)
if ! systemd-analyze verify --man=no "${units[@]}"; then
    echo "release-check: systemd-analyze verify failed" >&2
    fail=1
fi

[ "$fail" = 0 ] && echo "release-check: OK: no plants in $pkg (${#rust_words[@]} + ${#qemu_words[@]} fingerprints, present in the rig builds); ${#units[@]} units verified"
exit "$fail"
