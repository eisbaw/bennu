# acceptance/

What a run is judged by. Changes here go in their own commits, never mixed
with other paths (`just acceptance-commit-rule`, part of `just lint`), so a
fix cannot quietly weaken the test that caught the bug.

- `FORMATS.md`: wire protocol, ID query, client log, rig manifest, rig log,
  query result, verdict and reason codes, consistency and checker rules.
  Normative.
- `fixtures/<case>/`: hand-written evidence (`client.log`, `manifest`,
  `rig.log`, optional `query`, and `guest-frames` beside a rig log 3)
  and the `expected.verdict` the checker must
  print byte for byte. Expected verdicts are computed by hand from
  FORMATS.md, not by running the checker. Every reason code is produced by
  at least one case. Run by `crates/remus-harness/tests/fixtures.rs` in
  `just test`.
- `fakes.expected`: verdict and reason codes for each loopback fake server,
  run by `crates/remus-harness/tests/fakes.rs` in `just test`.
- `journey.expected`: verdict and reason codes of each journey run
  (the real guest under KVM): the unprotected journey
  (`remus-rig scenario unprotected`, no standby) and its planted
  `unprotected-noop-kill`; the stock live-migration journey
  (`migration`) and its planted `migration-no-announce`; the PoC-A
  full-checkpoint failover (`poc`) and its planted `poc-early-release`.
  In `just e2e`.
- `gate/<case>/`: hand-written output-gate evidence (`gate.log`, `frames`,
  optional `acks`)
  and the `expected.verdict` `remus-harness gate-check` must print byte for
  byte (FORMATS.md "Output gate evidence"); every gate reason code is
  produced by at least one case. Run by
  `crates/remus-harness/tests/gate_fixtures.rs` in `just test`.
- `gate.expected`: the gate verdict and reason codes of each rig gate run
  (`remus-rig scenario gate` and its planted `gate-early-release`; the
  PoC runs, gated by `sch_plug` or, for cuts in the fork, by QEMU's
  epoch-tagged queue, and its plants `poc-e-*`), in `just e2e`.
- `ramblocks.expected`: the non-shared RAM blocks of the reference
  machine, each `static` or `mutable` and the non-migration path the
  PoC-C oracle reads it through; an unlisted block fails the run.
- `devstate.ignore`: the device-state fields that may differ between the
  primary's state at a cut and the standby's after loading it (compared
  at promotion in every PoC journey), one field per entry with its reason;
  `devstate/<case>/` holds real captured pairs showing each entry differs
  without it, and a planted field off the list still failing
  (`crates/remus-rig/tests/devstate_ignore.rs`, in `just test`).
- `crashpoint.expected`: per crash-point run (`remus-rig scenario
  crash-*`), the named point, the generation the standby must activate
  and the outcome (whole, torn for the planted promote-without-redo, or
  not-reached). `crash-after-commit` and `crash-mid-apply-no-redo` are in
  `just e2e`; the other points are a sweep outside the gate.
- `BLINDSPOTS.md`: state no oracle path sees, and what backs each.
- `guest.expected`: the `remus-harness ids` result of each guest run of
  `remus-rig scenario guest` (a real KVM guest, honest and with a planted
  bug), in `just e2e`.

## Changing what a verdict is

A change that alters expected verdicts (formats, rules, fixtures) is made on
a local branch and merged with `git merge --no-ff`:

1. The `acceptance/`-only commit (FORMATS.md, fixtures) comes first. Only
   its tests may fail on their own (the code they describe is not there
   yet). Lint, the commit rule included, does not block commits (PRD
   decision 11), but this order is the recommended flow.
2. The code commit follows.
3. `git merge --no-ff` brings both onto the main branch. The gate
   (`just e2e`) must pass on every first-parent commit of the main branch,
   which the merge commit is; the branch commits are not.

The commit rule judges a merge by its own changes (`git diff-tree --cc`)
and by each non-merge commit it brings in (`HEAD^1..HEAD`; for a pending
merge, `HEAD..MERGE_HEAD`): a clean merge of compliant commits passes; a
merge that itself edits `acceptance/` and other paths fails, and so does a
merge of a branch commit that mixed them.

To judge a run by hand:

```
remus-harness check --client-log client.log --manifest manifest \
    --rig-log rig.log --query query [--guest-frames guest-frames]
```

(`cargo run -q -p remus-harness -- check ...` from the dev shell.) A rig
run directory is judged with `remus-harness check --run DIR`, and
`just replay DIR` re-judges it from its own files and compares with the
`verdict` recorded there.
