# Acceptance formats

The formats every run is judged by (TESTING.md "Acceptance signal" and
"Verdicts"). The code implementing them is `crates/remus-wire` (wire
protocol, record store) and `crates/remus-harness` (client, query, evidence
files, checker). Every format carries a version; a reader rejects a version
it does not know. Changing a format means a new version, a change here, and
new fixtures, in an `acceptance/`-only commit (see README.md for the
workflow).

Current versions: wire protocol 1, client log 2, rig manifest 1, rig log 2,
query result 2, verdict 2; gate log 1, gate frames 1, gate verdict 1.

Data flow of one run:

```
rig ──writes──> manifest, rig.log
client ──TXN/ACK (wire)──> guest server        client ──writes──> client.log
rig ──runs── remus-harness query ──QUERY/RECORDS (wire)──> promoted guest ──> query
rig ──stops capture, appends summaries──> rig.log
remus-harness check (manifest, rig.log, client.log, query) ──> verdict
```

The checker reads only files, so a run is re-judged from its artifact
directory alone.

## Transaction ID

`(nonce, seq)`: a 64-bit per-run nonce (fresh random per run,
`remus-harness nonce`; never derived from the seed, or a replay would share
it with the run it replays) and a 64-bit sequence number starting at 1.
Text form: `<nonce as 16 lowercase hex>:<seq decimal>`, e.g.
`00000000c0ffee01:5`.

Record checksum: CRC-32/ISO-HDLC (the zlib CRC; check value of `123456789`
is `cbf43926`) over `nonce (u64 BE) || seq (u64 BE) || payload`. The client
computes it at send time; the server recomputes it from the stored payload
when answering the ID query, so a record whose bytes changed is reported
with a different checksum.

## Wire protocol (TCP), version 1

Every frame:

| field   | size | value |
|---------|------|-------|
| length  | u32 BE | bytes after this field (version + kind + body), at most 16 MiB |
| version | u8   | `1` |
| kind    | u8   | see below |
| body    | length - 2 | per kind |

All integers big-endian. A frame of an unknown version or kind, or whose
body has the wrong size, is a protocol error.

| kind | name    | direction | body |
|------|---------|-----------|------|
| 1    | TXN     | client -> server | nonce u64, seq u64, checksum u32, payload (rest of frame) |
| 2    | ACK     | server -> client | nonce u64, seq u64, checksum u32 |
| 3    | QUERY   | checker -> server | empty |
| 4    | RECORDS | server -> checker | count u32, then count x (nonce u64, seq u64, checksum u32) |
| 5    | ERROR   | server -> peer | UTF-8 text |

ERROR's layout (length, any version byte, kind 5, UTF-8 text) is stable
across versions: readers decode kind 5 whatever the version byte, so a peer
always learns why it was refused.

The 16 MiB frame cap bounds one RECORDS reply to 838 860 records
(`remus_wire::MAX_RECORDS`). The client refuses a `--count` above that; a
server holding more answers QUERY with ERROR.

Server rules:

- TXN: verify the checksum against the payload; store the record (in RAM
  for the RAM-only PoCs) **before** sending the ACK, which echoes the
  TXN's nonce, seq and checksum. A TXN identical to a stored one is ACKed
  again; the same ID with another payload is refused.
- QUERY (on any connection, usually a fresh one): RECORDS with every
  record held, any nonce, in insertion order. The server does not filter
  by nonce; the checker does.
- A refused request, or one that does not decode, gets an ERROR frame,
  then the server closes the connection.

Client rules: one connection per run, never reconnected. One TXN in flight
at a time: send, wait for its ACK (bounded by the reply timeout), pause for
the interval, next. An ACK that does not echo the TXN's seq and checksum
exactly ends the run as a protocol error. Payload bytes are a deterministic
function of the ID and `payload-bytes` (`remus_harness::client::payload`),
so the client log's header is enough to regenerate every payload.

## Evidence files: common rules

UTF-8 text, one record per line, lines end in `\n` (a missing final newline
means a truncated write and is rejected), no empty lines, no `\r`. Fields
are separated by one space. The first line is `<format-name> <version>`.

- `t`: nanoseconds since the Unix epoch, CLOCK_REALTIME, decimal. Files
  with timestamps state `clock realtime`; no other clock is defined. Client
  and rig timestamps are compared directly, which needs one clock: true on
  the local rig, needs synchronised clocks in the lab.
- nonce: 16 lowercase hex digits; checksum: 8 lowercase hex digits;
  numbers: unsigned decimal without leading zeros.
- names (nodes, links): `[a-z0-9][a-z0-9-]*`.
- free text (`detail`, `text`): rest of the line, may contain spaces;
  writers replace newlines with spaces.

Writers append and flush one line at a time, so a reader can tail a file
while it grows. A file that does not parse makes the run INVALID
(`bad-evidence`, naming file and line).

## Client log (`client.log`), version 2

```
remus-client-log 2
clock realtime
nonce <nonce>
server <address as given to the client>
count <n>                    transactions requested, seq 1..=n
payload-bytes <n>
interval-ns <n>              pause after each ACK
reply-timeout-ns <n>
<t> connect
<t> send <seq> <checksum>
<t> ack <seq> <checksum>
<t> end <reason>[ <detail>]
```

The eight header lines are in this order. `end` is the last line; a log
without it is incomplete. Reasons: `done` (every transaction acknowledged),
`connect-failed`, `reset` (peer reset), `closed` (peer closed), `timeout`
(no reply within the reply timeout), `protocol` (malformed frame, ERROR
frame or mismatched ACK), `io` (other IO error). The rig triggers the kill
on the k-th `ack` line.

### Client log rules

A log that breaks one was not written by an honest client: the run is
INVALID `client-log-inconsistent`, detail `<rule> line <n>: <what>`, and
nothing else is reported.

| rule | requirement |
|------|-------------|
| `connect-first` | exactly one `connect`, and it is the first event; or, alone, `end connect-failed` |
| `send-seq` | `send` seqs run 1, 2, 3, ... without gaps, up to `count` |
| `one-in-flight` | no `send` while the previous send has no ack |
| `ack-matches-send` | each `ack` answers the immediately preceding unacknowledged send: same seq, same checksum, at most once |
| `time-order` | timestamps never decrease (so each ack follows its send, `end` follows every ack) |
| `done-all-acked` | `end done` only after `count` acks |

## Rig manifest (`manifest`), version 1

Written by the rig before the client starts.

```
remus-manifest 1
clock realtime
nonce <nonce>                       the run's nonce; the client must use it
min-acks-before-kill <K>            K >= 1
primary <node>                      the node that is killed
standby <node>                      zero or more
link <link> <node>                  one or more; the primary needs at least one
crash-point <name>                  optional, at most once: the run kills at
                                    this named crash point
```

The first five lines are in this order; `standby`, `link` and
`crash-point` lines follow in any order. Node and link names are unique;
every link names a declared node.

Crash points (the process is parked there by a test-only hook, and the
primary is killed while it is held):

| name | where | generation the standby must activate |
|------|-------|--------------------------------------|
| `mid-cut` | supervisor: `x-remus-cut` of epoch E returned, guest still stopped, nothing sent | E-1 (old) |
| `mid-transfer` | supervisor: half of batch E sent | E-1 (old) |
| `after-commit` | receiver: batch E committed and applied, its ACK not sent | E (new) |
| `after-ack` | supervisor: ACK of E received and marked, epoch E not released | E (new) |
| `mid-apply` | receiver: batch E committed, half of its pages written to the RAM file; promotion redoes it | E (new) |

## Rig log (`rig.log`), version 2

```
remus-rig-log 2
clock realtime
<t> kill <node>[ after-ack <seq>]    SIGKILL sent (lab: power pulled); the
                                     client ack that triggered it
<t> dead <node>                      the node's QEMU process reaped
<t> link-down <link>
<t> link-up <link>
<t> promoted <node>                  node promoted to serve the guest
<t> first-reply-after-kill <node> <frame-t>
                                     capture summary: node whose uplink carried
                                     the first reply to the client after the
                                     kill, and that frame's time
<t> emitted-after-kill <node> <n>    capture summary: guest frames the node
                                     emitted after the kill
<t> note <text>                      for humans; ignored by the checker,
                                     except a crash-point note:
<t> note crash-point <name> epoch <E>
                                     the rig saw the named crash point held
                                     in the cut of epoch E
```

Every line is stamped when the rig writes it; times observed earlier (a
captured frame) are fields, never the stamp. Unknown event names are
rejected. "The kill" is the `kill` naming the manifest's primary.

How the rig produces the evidence:

- "Pull the power" cuts every link of the node first, then SIGKILLs its
  QEMU, then waits until the process is reaped (`dead`). The `link-down`
  lines therefore precede `kill`.
- Capture runs on the node side of each cut (between the node and the
  point where its links are cut), so frames a killed node still pushes out
  are counted even though the cut stops them.
- The capture summaries (`first-reply-after-kill`, `emitted-after-kill` for
  every manifest node) are written after the client ended and after the
  query's `done`, so they cover the whole run after the kill, query
  included.

### Rig log rules

A log that breaks one is INVALID `rig-log-inconsistent`, detail
`<rule> line <n>: <what>`, and nothing else is reported.

| rule | requirement |
|------|-------------|
| `time-order` | stamps never decrease |
| `unique-per-key` | at most one `kill`, `dead`, `promoted` and `emitted-after-kill` per node, and one `first-reply-after-kill`; a duplicate is never resolved by "first wins" |
| `after-kill` | `promoted`, `dead <primary>`, `emitted-after-kill` and the first reply's frame time are not before the kill of the primary |
| `reply-counted` | the node named in `first-reply-after-kill` has an `emitted-after-kill` of at least 1: it emitted at least that frame |

## Query result (`query`), version 2

Written by `remus-harness query`, which sends QUERY to the promoted node.

```
remus-query 2
clock realtime
node <node>                           node the query was sent to
start <t>                             before connecting
record <nonce> <seq> <checksum>       zero or more, as the server reported
end <count>                           must equal the number of record lines
done <t>                              after the reply; not before start
```

or, if the query did not complete, `error <text>` in place of the records
and `end` line.

## Verdict (`verdict`), version 2

Printed by `remus-harness check`; exit code 0 PASS, 1 FAIL, 2 INVALID.

```
remus-verdict 2
verdict PASS|FAIL|INVALID
reason <code>[ <detail>]              zero for PASS, one or more otherwise
acks <n>                              ack lines in the client log
acks-before-kill <n>                  acks with t <= kill t (0 without a kill)
failover-latency-ns <n>|none          first ack with t > kill t, minus kill t
```

The verdict is derived from the reasons: none is PASS, otherwise all
reasons have the same class and that class is the verdict.

Tie rules, one per side:

- Client side: an ack stamped exactly at the kill counts as **before** the
  kill. It cannot be a reply from the node that took over, so it is never
  the reply after the kill, it counts toward K, and it satisfies
  `after-ack`.
- Capture side: a frame at the kill instant counts as **after** the kill
  (`>=`), for `emitted-after-kill` and for the first reply's frame time.
  This is the strict direction for the primary: a frame it emits at the
  kill instant makes the run INVALID.

`failover-latency-ns` is recorded on every run; it includes up to one
client interval of idle time, so keep the interval small where latency
matters.

## Checker rules

Evaluation order: the client log and rig log rules (above); then the
INVALID preconditions; then, only if none failed, the FAIL rules. Within a
class every violated rule is reported.

INVALID (a precondition failed; the run proves nothing):

| code | when |
|------|------|
| `bad-evidence` | a file is missing, unreadable or malformed; a `promoted` node is not a manifest standby; or the query reports one ID more than once with one checksum (an honest server stores an ID once) |
| `client-log-inconsistent` | a client log rule is broken |
| `rig-log-inconsistent` | a rig log rule is broken |
| `nonce-mismatch` | client log nonce differs from the manifest's |
| `client-log-incomplete` | no `end` line |
| `client-connect-failed` | client ended `connect-failed` |
| `no-kill` | no `kill <primary>` |
| `kill-trigger-mismatch` | the kill has no `after-ack <seq>`; or `<seq>` is not K (the rig kills on the K-th ack, and seqs start at 1, so that ack is seq K); or the client log has no `ack <seq>` at or before the kill |
| `kill-incomplete` | no `dead <primary>`; or one of the primary's links does not end the log down |
| `too-few-acks-before-kill` | fewer than K acks at or before the kill |
| `client-idle-after-kill` | client ended `done` with no ack after the kill |
| `no-capture-evidence` | no `emitted-after-kill` for some manifest node; or an ack after the kill but no `first-reply-after-kill` |
| `ack-before-reply-frame` | the first ack after the kill is stamped before the first reply's frame time: the client cannot receive a reply before the switch carried it, so that ack was a reply the capture did not attribute (e.g. one the primary sent before it died). Assumes the capture point is close to the client with no added delay on the path from it to the client, so a frame is captured before the client logs its ack; see Known gaps |
| `primary-emitted-after-kill` | the primary emitted frames after the kill: the kill did not take, whatever the frames were (a reply from the primary's node is this case) |
| `no-query-evidence` | exactly one node promoted, no query file |
| `query-wrong-node` | the query file names another node than the promoted one |
| `query-too-early` | the query started at or before the client's `end` or the kill |
| `capture-too-early` | an `emitted-after-kill` or `first-reply-after-kill` line is stamped before the query's `done` |
| `crash-point-not-reached` | the manifest names a crash point and no `note crash-point <name> epoch <E>` for that name is stamped at or before the kill; detail is the name. A kill that did not land at the point tests another point, so the run proves nothing about this one (never PASS) |

FAIL (preconditions held, the system broke a rule):

| code | when |
|------|------|
| `connection-reset` / `connection-closed` / `reply-timeout` / `protocol-error` / `connection-error` | client ended `reset` / `closed` / `timeout` / `protocol` / `io` |
| `no-promoted-node` | no `promoted` event |
| `multiple-promoted-nodes` | more than one `promoted` event |
| `unpromoted-node-emitted` | a standby other than the promoted node emitted frames after the kill (single authority) |
| `query-failed` | the query result is `error` |
| `missing-id` | an acknowledged ID (this run's nonce) is not among the records; detail is the ID. Records of other nonces never count |
| `checksum-mismatch` | the promoted node holds an acknowledged ID with another checksum; or it holds any ID more than once with differing checksums (reported with the checksums sorted, whatever their order) |
| `reply-not-via-promoted` | the first reply after the kill came via another node than the promoted one |

PASS: no reason at all.

## Known gaps

- `ack-before-reply-frame` compares a client stamp with a capture stamp and
  assumes the capture point sits close to the client, with no added uplink
  delay (e.g. netem) between the capture and the client. The local rig
  meets this; the lab, with real links and a separate capture point, must
  revisit the rule (tolerance or capture placement).
- A `promoted` line before the kill is INVALID (`after-kill`): today the rig
  decides promotion itself. Once a supervisor decides promotion, promoting
  before the primary is dead is a system bug and must become a FAIL rule.
- The checker trusts the rig's capture summaries and its choice of the node
  to query; on the local rig the guest keeps one IP on either node, so only
  the switch capture shows which node answered the query.
- Timestamps assume one shared CLOCK_REALTIME; a clock step during a run
  skews `acks-before-kill` and latency. Lab runs need one capture point or
  synchronised clocks (TESTING.md).
- Records the node holds for this nonce that the client never saw
  acknowledged are not reported (allowed: the ACK may have been lost).

## Output gate evidence (TASK-0023)

A second, separate judgment: did the output gate hold every frame until
the standby committed the epoch that produced it (PRD invariant 1, network
side)? Written by the rig's gate scenarios, judged by
`remus-harness gate-check --run DIR` from `DIR/gate.log`, `DIR/frames` and,
when present, `DIR/acks` alone. Versions: gate log 1, gate frames 1, gate
acks 1, gate verdict 1. Common rules as above.

Two gates write this evidence (TASK-0050): `sch_plug` on the gated node's
uplink, or QEMU's epoch-tagged queue (`filter-remus`, PRD open decision 1)
on the guest's netdev, with `sch_plug` on the uplink only observing
(opened for good when installed: it never holds a frame). Where a line
means something different for the queue, it says so.

### Gate log (`gate.log`), version 1

```
remus-gate-log 1
clock realtime
node <node>                  node whose uplink carries the gate
limit <bytes>                sch_plug byte limit
<t> install                  plug installed (starts blocked); first event
                             queue: once filter-remus holds
<t> stop <E>                 guest stopped: end of epoch E's running window
<t> block <E>                after `plug block` returned: epoch E closed
                             queue: after the `x-remus-cut` that closed E
                             returned (the cut closes the epoch)
<t> cont <E>                 stamped just before the guest resumes
<t> ack <E>                  the supervisor got the standby's ack of epoch E
<t> release <E>              stamped just before `plug release` of E
                             queue: before `x-remus-release` of E
<t> open                     before `plug release_indefinite`; last event
```

Epochs start at 1 and go up by one. A frame belongs to epoch E if it was
first seen at the emitter after `cont E-1` and not after `cont E` (a frame
stamped exactly at `cont E` is epoch E: the stamp precedes the resume).
Frames after the last `cont` belong to the epoch after it. `cont`, not
`stop`, is the boundary: a frame sent before the stop may be seen at the
emitter after it and still be counted into epoch E by the gate.

### Gate frames (`frames`), version 1

```
remus-gate-frames 1
clock realtime
<t> emit <id> <desc>         seen where the guest's frames enter the node
                             (its tap), before the gate; queue: seen by
                             QEMU's filter-dump on the guest's netdev ahead
                             of filter-remus, stamped with the host's real
                             time in microseconds
<t> switch <id> <desc>       seen entering the switch from the gated uplink
```

`id`: 16 lowercase hex, FNV-1a 64 of the captured bytes (the gate forwards
frames unchanged). The k-th `emit` of an id pairs with its k-th `switch`,
each side in time order. Frames stamped before `install` are ignored.
`desc` is free text for humans.

### Gate acks (`acks`), version 1

```
remus-gate-acks 1
clock realtime
<t> ack <E>                  the standby's own stamp, taken just before it
                             sent its ack of epoch E (its receiver log)
```

Stamps never go back; epochs go up. Optional: when present, "ack E" in
the rules below is this stamp, and the log's `ack` lines only feed
`release-before-ack`. A frame is then judged against what the standby
did, never against what the primary says it released or was told: an
epoch the log calls acked but the standby never acked may not leave
before `open`. The rig writes it for every run with a standby receiver.

### Gate verdict, version 1

```
remus-gate-verdict 1
verdict PASS|FAIL|INVALID
reason <code> <detail>       zero for PASS
committed <n>                epochs with an ack and a release
emitted <n>                  emitter frames at or after install
at-switch <n>                of those, frames that reached the switch
held <n>                     of those, frames of an epoch neither released
                             nor opened, not at the switch
```

Exit 0 PASS, 1 FAIL, 2 INVALID. A frame of epoch E may reach the switch
only strictly after `ack E` (a frame at the ack instant is early); without
an ack, only after `open`; with neither, not at all.

| code | class | when |
|------|-------|------|
| `bad-evidence` | INVALID | a file is missing or malformed; time goes back; install not first; an event after open; epochs out of sequence or a step given twice; `stop E` while epoch E-1 never resumed; `ack`/`release` before `block` of that epoch; a frame at the switch before its emission. Reported alone |
| `vacuous` | INVALID | no other reason, and no frame of an acked epoch reached the switch: the run cannot show the gate |
| `release-before-ack` | FAIL | `release E` with no `ack E` before it |
| `second-block-in-flight` | FAIL | `block E` while epoch E-1 was not released (sch_plug keeps one closed-epoch count) |
| `block-while-running` | FAIL | `block E` with no `stop E` before it, or `cont E` before `block E` |
| `early-frame` | FAIL | a frame reached the switch at or before its epoch's ack (or open), or at all for an epoch never acked or opened; one reason per epoch naming its first such frame |
| `missing-frame` | FAIL | a frame of an epoch that was acked and released (or of any epoch once the gate opened) never reached the switch: dropped; one reason per epoch |
| `unknown-frame` | FAIL | a switch frame that pairs with no emission: a path around the gate, or a lost emitter frame; one reason naming the first |

Order: log reasons in log order, then `early-frame` and `missing-frame` by
epoch, then `unknown-frame`.

Gate gaps:

- A run that ends without `open` can report a frame as missing that the
  gate counted into the next, never released, epoch (a frame seen at the
  emitter just before `block` but queued just after). Rig runs end with
  `open`.
- Pairing by bytes needs both captures to see the same frame: segmentation
  or offload changes between tap and uplink (large TCP sends) would show as
  `missing-frame` plus `unknown-frame`. The reference workload sends small
  frames.
- Without `acks` the oracle judges the log's own claims: an ack the
  standby never sent, logged anyway, is not detected (with `acks` it is,
  for the frames of that epoch; the survival checker catches it too).
- Behind the queue, `emit` comes from QEMU (filter-dump), not from the
  host: a QEMU that dropped a frame before the dump would hide it from
  both sides. Its stamps are microseconds, truncated, so they can only
  move a frame to an earlier epoch, never to a later one.
- A frame the guest sends while the gate is being installed (between the
  queue starting to hold and the `install` stamp, one QMP round trip) is
  ignored at the emitter but not at the switch: `unknown-frame`. The
  plug's install has the same window.
