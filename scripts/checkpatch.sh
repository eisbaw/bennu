#!/usr/bin/env bash
# QEMU's checkpatch.pl on the fork: every commit of qemu/ past the pinned
# upstream tag, after a fixture patch shows that checkpatch still bites.
# Errors fail; warnings are printed (the MAINTAINERS reminder for new files
# is expected). Run from the repo root (`just checkpatch`).
set -euo pipefail

# Pinned upstream release (PRD decision 3); the fork branch starts there.
base=v11.1.4
checkpatch=qemu/scripts/checkpatch.pl
fixture=tests/checkpatch/tab-indent.patch
want='ERROR: code indent should never use tabs'

# --no-signoff: a Signed-off-by is the owner's own certification (DCO), so
# its absence is not judged here; checkpatch would otherwise report
# "ERROR: Missing Signed-off-by: line(s)" on every fork commit.
run_checkpatch() { perl "$checkpatch" --no-color --no-signoff "$@"; }

if out=$(run_checkpatch "$fixture" 2>&1); then
    echo "checkpatch: the fixture $fixture passed; checkpatch is blind" >&2
    exit 1
fi
if ! grep -qF "$want" <<<"$out"; then
    echo "checkpatch: the fixture $fixture failed without '$want':" >&2
    echo "$out" >&2
    exit 1
fi

commits=$(git -C qemu rev-list --reverse "$base..HEAD")
if [ -z "$commits" ]; then
    echo "checkpatch: qemu/ has no commits past $base" >&2
    exit 1
fi
bad=0
n=0
for c in $commits; do
    n=$((n + 1))
    if ! git -C qemu format-patch --stdout -1 "$c" | run_checkpatch --terse - | sed "s/^-:/$(git -C qemu rev-parse --short "$c"):/"; then
        bad=$((bad + 1))
    fi
done
echo "checkpatch: $n fork commit(s) past $base, $bad with errors (Signed-off-by not judged: the owner's to add)"
[ "$bad" -eq 0 ]
