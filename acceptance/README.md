# acceptance/

What a run is judged by. Changes here go in their own commits, never mixed
with other paths (`just acceptance-commit-rule`, part of `just lint`), so a
fix cannot quietly weaken the test that caught the bug.

- `FORMATS.md`: wire protocol, ID query, client log, rig manifest, rig log,
  query result, verdict and reason codes, checker rules. Normative.
- `fixtures/<case>/`: hand-written evidence (`client.log`, `manifest`,
  `rig.log`, optional `query`) and the `expected.verdict` the checker must
  print byte for byte. Expected verdicts are computed by hand, not by
  running the checker. Every reason code is produced by at least one case.
  Run by `crates/remus-harness/tests/fixtures.rs` in `just test`.
- `fakes.expected`: verdict and reason codes for each loopback fake server
  (honest, lossy, resetting, stale), run by
  `crates/remus-harness/tests/fakes.rs` in `just test`.

To judge a run by hand:

```
remus-harness check --client-log client.log --manifest manifest \
    --rig-log rig.log --query query
```

(`cargo run -q -p remus-harness -- check ...` from the dev shell.)
