# Acceptance formats, version 1

The formats every run is judged by (TESTING.md "Acceptance signal" and
"Verdicts"). The code implementing them is `crates/remus-wire` (wire
protocol, record store) and `crates/remus-harness` (client, query, evidence
files, checker). Every format carries a version; a reader rejects a version
it does not know. Changing a format means a new version, a change here, and
new fixtures, in an `acceptance/`-only commit apart from the code.

Data flow of one run:

```
rig ──writes──> manifest, rig.log
client ──TXN/ACK (wire)──> guest server        client ──writes──> client.log
rig ──runs── remus-harness query ──QUERY/RECORDS (wire)──> promoted guest ──> query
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

## Wire protocol (TCP)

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

Server rules:

- TXN: verify the checksum against the payload; store the record (in RAM
  for the RAM-only PoCs) **before** sending the ACK, which echoes the
  TXN's nonce, seq and checksum. A TXN identical to a stored one is ACKed
  again; the same ID with another payload is refused.
- QUERY (on any connection, usually a fresh one): RECORDS with every
  record held, any nonce, in insertion order. The server does not filter
  by nonce; the checker does.
- A refused or malformed request gets an ERROR frame, then the server
  closes the connection.

Client rules: one connection per run, never reconnected. One TXN in flight
at a time: send, wait for its ACK (bounded by the reply timeout), pause for
the interval, next. An ACK that does not echo the TXN exactly ends the run
as a protocol error. Payload bytes are a deterministic function of the ID
(`client::payload`), so they can be regenerated from the log.

## Evidence files: common rules

UTF-8 text, one record per line, lines end in `\n` (a missing final newline
means a truncated write and is rejected), no empty lines, no `\r`. Fields
are separated by one space. The first line is `<format-name> <version>`.

- `t`: nanoseconds since the Unix epoch, CLOCK_REALTIME, decimal. Files
  with timestamps state `clock realtime`; v1 knows no other clock. Client
  and rig timestamps are compared directly, which needs one clock: true on
  the local rig, needs synchronised clocks in the lab.
- nonce: 16 lowercase hex digits; checksum: 8 lowercase hex digits;
  numbers: unsigned decimal without leading zeros.
- names (nodes, links): `[a-z0-9][a-z0-9-]*`.
- free text (`detail`, `text`): rest of the line, may contain spaces;
  writers replace newlines with spaces.

Writers append and flush one line at a time, so a reader can tail a file
while it grows.

## Client log (`client.log`)

```
remus-client-log 1
clock realtime
nonce <nonce>
server <address as given to the client>
<t> connect
<t> send <seq> <checksum>
<t> ack <seq> <checksum>
<t> end <reason>[ <detail>]
```

`end` is the last line; a log without it is incomplete. Reasons: `done`
(every transaction acknowledged), `connect-failed`, `reset` (peer reset),
`closed` (peer closed), `timeout` (no reply within the reply timeout),
`protocol` (malformed frame, ERROR frame or mismatched ACK), `io` (other IO
error). The rig triggers the kill on the k-th `ack` line.

## Rig manifest (`manifest`)

Written by the rig before the client starts.

```
remus-manifest 1
clock realtime
nonce <nonce>                       the run's nonce; the client must use it
min-acks-before-kill <K>            K >= 1
primary <node>                      the node that is killed
standby <node>                      zero or more
link <link> <node>                  one or more; the primary needs at least one
```

The first five lines are in this order; `standby` and `link` lines follow
in any order. Node and link names are unique; every link names a declared
node.

## Rig log (`rig.log`)

```
remus-rig-log 1
clock realtime
<t> kill <node>                      SIGKILL sent (lab: power pulled)
<t> pid-gone <node>                  the node's QEMU PID observed gone
<t> link-down <link>
<t> link-up <link>
<t> promoted <node>                  node promoted to serve the guest
<t> emitted-after-kill <node> <n>    switch capture: guest frames the node's links
                                     emitted after the kill (t: when summarised)
<t> first-reply-after-kill <node>    switch capture: node whose uplink carried the
                                     first reply to the client after the kill
                                     (t: that frame's time)
<t> note <text>                      for humans; ignored by the checker
```

Unknown event names are rejected. "The kill" is the first `kill` naming the
manifest's primary.

## Query result (`query`)

Written by `remus-harness query`, which sends QUERY to the promoted node.

```
remus-query 1
node <node>                           node the query was sent to
record <nonce> <seq> <checksum>       zero or more, as the server reported
end <count>                           must equal the number of record lines
```

or, if the query did not complete:

```
remus-query 1
node <node>
error <text>
```

## Verdict (`verdict`)

Printed by `remus-harness check`; exit code 0 PASS, 1 FAIL, 2 INVALID.

```
remus-verdict 1
verdict PASS|FAIL|INVALID
reason <code>[ <detail>]              zero for PASS, one or more otherwise
acks <n>                              ack lines in the client log
acks-before-kill <n>                  acks with t < kill t (0 without a kill)
failover-latency-ns <n>|none          first ack with t >= kill t, minus kill t
```

The verdict is derived from the reasons: none is PASS, otherwise all
reasons have the same class and that class is the verdict.
`failover-latency-ns` is recorded on every run; it includes up to one
client interval of idle time, so keep the interval small where latency
matters.

## Checker rules

INVALID (a precondition failed; the run proves nothing). All are evaluated
and all failing ones are reported; FAIL rules are then not evaluated.

| code | when |
|------|------|
| `bad-evidence` | a file is missing, unreadable or malformed; or a `promoted` node is not a manifest standby |
| `nonce-mismatch` | client log nonce differs from the manifest's |
| `client-log-incomplete` | no `end` line |
| `client-connect-failed` | client ended `connect-failed` |
| `no-kill` | no `kill <primary>` |
| `kill-incomplete` | no `pid-gone <primary>` at or after the kill; or one of the primary's links does not end the log down |
| `too-few-acks-before-kill` | fewer than K acks before the kill |
| `client-idle-after-kill` | client ended `done` with no ack at or after the kill |
| `no-capture-evidence` | no `emitted-after-kill <primary>`; or an ack after the kill but no `first-reply-after-kill` |
| `primary-emitted-after-kill` | the primary emitted frames after the kill |
| `no-query-evidence` | exactly one node promoted, no query file |
| `query-wrong-node` | the query file names another node than the promoted one |

FAIL (preconditions held, the system broke a rule). All failing rules are
reported.

| code | when |
|------|------|
| `connection-reset` / `connection-closed` / `reply-timeout` / `protocol-error` / `connection-error` | client ended `reset` / `closed` / `timeout` / `protocol` / `io` |
| `no-promoted-node` | no `promoted` event |
| `multiple-promoted-nodes` | more than one `promoted` event |
| `query-failed` | the query result is `error` |
| `missing-id` | an acknowledged ID (this run's nonce) is not among the records; detail is the ID. Records of other nonces never count |
| `checksum-mismatch` | the promoted node holds the ID with another checksum |
| `reply-not-via-promoted` | first reply after the kill came via another node than the promoted one |

PASS: no reason at all.

TESTING.md lists "a reply after the kill came from the primary's node" as a
FAIL. Any frame from the primary after the kill already fails the
precondition "no packet left the primary's node", so v1 reports that case as
INVALID `primary-emitted-after-kill`; `reply-not-via-promoted` covers a reply
via any other non-promoted node.

## Known gaps

- The checker trusts the rig's capture summary and its choice of the node
  to query; on the local rig the guest keeps one IP on either node, so only
  the switch capture shows which node answered the query.
- Timestamps assume one shared CLOCK_REALTIME; a clock step during a run
  skews `acks-before-kill` and latency. Lab runs need one capture point or
  synchronised clocks (TESTING.md).
- Records the node holds for this nonce that the client never saw
  acknowledged are not reported (allowed: the ACK may have been lost).
