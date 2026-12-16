# Acceptance formats

The formats every run is judged by (TESTING.md "Acceptance signal" and
"Verdicts"). The code implementing them is `crates/bennu-wire` (wire
protocol, record store) and `crates/bennu-harness` (client, query, evidence
files, checker). Every format carries a version; a reader rejects a version
it does not know. Changing a format means a new version, a change here, and
new fixtures, in an `acceptance/`-only commit (see README.md for the
workflow).

Current versions: wire protocol 1, client log 2, rig manifest 2, rig log 3,
guest frames 1, query result 2, verdict 2; gate log 1, gate frames 1, gate
verdict 1. The checker still reads rig manifest 1 and rig log 2: each is
the newer grammar without the lines the newer version added.

Data flow of one run:

```
rig ──writes──> manifest, rig.log
client ──TXN/ACK (wire)──> guest server        client ──writes──> client.log
rig ──runs── bennu-harness query ──QUERY/RECORDS (wire)──> promoted guest ──> query
rig ──stops capture, writes──> guest-frames  (rig log 2: appended summaries)
bennu-harness check (manifest, rig.log, client.log, query, guest-frames) ──> verdict
```

The checker reads only files, so a run is re-judged from its artifact
directory alone.

## Vocabulary: a checkpoint's states

Two parties and two kinds of ack: the client's `ack` of a transaction
(the guest server's reply, client log) and the standby's ack of an epoch
(replication). Unqualified, "acked E" in the rig's and gate's formats
means the latter. An epoch E passes through these states, in this order:

| word | where | means |
|------|-------|-------|
| stored | standby, PoC-A (`receiver.log` `stored E`) | the whole checkpoint file published under `current` (staged, fsynced, renamed); the ack is sent after it |
| committed | standby, delta and cut PoCs (`receiver.log` `committed E`) | batch E received whole, checked (length, CRC, parent, device-state CRC) and written as its redo record `batch-E` (staged, fsynced, renamed), with the whole device state. Promotable from here on (PRD decision 2) |
| acked | standby sends, primary reads (`gate.log` `ack E`; gate acks `ack E`) | the standby's ack of E is on the wire: stamped just before it is sent (`committed E` is that stamp), marked by the supervisor once read. The primary may release E's held output only after it |
| applied | standby (`receiver.log` `applied E`) | E's pages written into the standby's RAM file and older records dropped; since TASK-0080 this follows the ack. A promotion that finds E committed but not applied redoes it |
| archived | standby, PoC-I (`receiver.log` `archived E ns <n>`) | E's redo record hard-linked into the archive log (`receive --archive DIR`) as an immutable record, after the ack and before the apply; `<n>` is what the link cost. Not a state the output commit waits on: a cursor (an epoch) reads it later |
| released | primary (`gate.log` `release E`) | E's held guest frames let out of the gate |
| re-emitted | promoted standby, PoC-J (`receiver.log` `re-emitted E frames <n>`) | E's held guest frames, carried in batch E (`x-bennu-cut` `frames`), sent again by the standby that promoted E, after the witness's grant and the promotion. The old primary may have released them already (the client drops the duplicates) or died before it did. Only after the fence: a standby that re-emits while the primary holds authority is a second emitter (`two-emitters`) |

So an ack means committed, never applied: the primary can release E while
the standby is still applying it, and promotion covers that by the redo.
Re-emitted is a word for the promoted standby only, not a state E passes
through on the way to released. Its ingress counterpart is not a state
of E either: after the same grant and promotion, the standby injects
into the guest the client frames it journaled since the ack of E's
parent (`receiver.log` `injected <n> since <t>`); a segment the guest
already has is a duplicate its TCP drops. With K epochs in flight
(PoC-G) the cut of E follows the primary's read of the ack of E's K-th
ancestor, so the journal is replayed from that ack instead.

## Transaction ID

`(nonce, seq)`: a 64-bit per-run nonce (fresh random per run,
`bennu-harness nonce`; never derived from the seed, or a replay would share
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
(`bennu_wire::MAX_RECORDS`). The client refuses a `--count` above that; a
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
function of the ID and `payload-bytes` (`bennu_harness::client::payload`),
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
bennu-client-log 2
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

## Rig manifest (`manifest`), version 2

Written by the rig before the client starts.

```
bennu-manifest 2
clock realtime
nonce <nonce>                       the run's nonce; the client must use it
min-acks-before-kill <K>            K >= 1
primary <node>                      the node serving first; the authority
                                    change (kill or fence) names it
standby <node>                      zero or more
link <link> <node>                  one or more; the primary needs at least one
crash-point <name>                  optional, at most once: the run kills at
                                    this named crash point
expect promoted <node>|none         optional, all three or none: the case's
expect emitters <node>...|none      expected outcome, declared before the
expect serving <node>|none          run (version 2)
expect protected yes|no             optional, only with the three above
                                    (TASK-0154): whether protection
                                    survived the run
```

The first five lines are in this order; `standby`, `link`, `crash-point`
and `expect` lines follow in any order. Node and link names are unique;
every link names a declared node. `expect promoted` names a standby,
`expect emitters` one or more distinct declared nodes, `expect serving`
a declared node.

A declared outcome replaces the implied one (exactly one standby is
promoted, after the authority change only it emits, and it is the node
queried):

- `promoted`: the `promoted` nodes of the rig log are exactly this node,
  or there are none.
- `emitters`: the nodes that delivered guest frames at or after the
  authority change (see "Guest frames") are exactly these, or none.
- `serving`: the node the query must name and whose records are judged.
  `none`: no node is expected to hold the acknowledged IDs; no query is
  required and none is judged.
- `protected` (TASK-0154): `yes` if the witness's term is the same in
  the rig log's first and last `lease` lines (nobody was granted a
  term: no failover, and the primary never went sole holder, PRD
  decision 15), `no` otherwise. Judged from the witness's own record,
  not from a node's report.

Judging a declared outcome needs guest frames.

Crash points (the process is parked there by a test-only hook, and the
primary is killed while it is held):

| name | where | generation the standby must activate |
|------|-------|--------------------------------------|
| `mid-cut` | supervisor: `x-bennu-cut` of epoch E returned, guest still stopped, nothing sent | E-1 (old) |
| `mid-transfer` | supervisor: half of batch E sent | E-1 (old) |
| `after-commit` | receiver: batch E committed (the redo record written), its ACK not sent, its pages not applied | E (new) |
| `after-ack` | supervisor: ACK of E received and marked, epoch E not released | E (new) |
| `mid-apply` | receiver: batch E committed and ACKed, half of its pages written to the RAM file; promotion redoes it | E (new) |
| `ack-before-commit` | planted, receiver: the ACK of E sent, its redo record not written (a bug the generation check names) | E (new); E-1 is activated |
| `mid-preship` | receiver (PoC-F): at least one pre-shipped page of epoch E staged, batch E not received | E-1 (old) |

## Rig log (`rig.log`), version 3

```
bennu-rig-log 3
clock realtime
<t> kill <node>[ after-ack <seq>]    SIGKILL sent (lab: power pulled); the
                                     client ack that triggered it
<t> dead <node>                      the node's QEMU process reaped
<t> fence <node>                     the node's switch ports are cut (the
                                     fence agent confirmed); the node is
                                     not killed (version 3)
<t> link-down <link>[ after-ack <seq>]
                                     the link is cut; after-ack (version 3):
                                     the cut is the fault of a fence run,
                                     triggered by that client ack
<t> link-up <link>
<t> freeze <process> after-ack <seq> (version 3) a process of a node,
                                     named <node>-<name>, is frozen
                                     (SIGSTOP, every thread seen stopped)
                                     with its links up: the fault of a
                                     fence run, triggered by that client
                                     ack
<t> plant <process> <what> after-ack <seq>
                                     (version 3) a planted bug <what> armed
                                     in a process of a node, named
                                     <node>-<name>, its links up: the fault
                                     of a kept run, triggered by that
                                     client ack (TASK-0169)
<t> weather <link> <label>[ after-ack <seq>]
                                     (version 3) the link's netem changed
                                     to the weather step <label> (the
                                     run's `weather` schedule says what it
                                     is); after-ack: the step is the fault
                                     of a fence or kept run (TASK-0128)
<t> promoted <node>                  the rig promoted the node to serve the
                                     guest
<t> promoted <node> rarp|query-status <seen-t>
                                     (version 3) the node promoted itself and
                                     the rig saw it: its first RARP in the
                                     capture at <seen-t>, or the first
                                     `query-status` poll answering running,
                                     <seen-t> stamped after the answer
<t> lease <term> <holder>            (TASK-0154) the witness's lease as its
                                     state file holds it, read by the rig:
                                     once after the witness started and
                                     once after the client ended
<t> note <text>                      for humans; ignored by the checker,
                                     except a crash-point note:
<t> note crash-point <name> epoch <E>
                                     the rig saw the named crash point held
                                     in the cut of epoch E
```

Version 2 also had the capture summaries, written after the client ended
and after the query's `done`, and no `fence`, trigger on `link-down` or
observed `promoted`:

```
<t> first-reply-after-kill <node> <frame-t>
                                     node whose uplink carried the first
                                     reply to the client after the kill, and
                                     that frame's time
<t> emitted-after-kill <node> <n>    guest frames the node emitted after the
                                     kill
```

A version 3 run has a guest frames file instead (see "Guest frames"),
from which the checker derives what the summaries said.

Every line is stamped when the rig writes it; times observed earlier (a
captured frame, a poll's answer) are fields, never the stamp. Unknown
event names are rejected.

**The kill** in the rules and codes below is the authority change: the
`kill` or the `fence` naming the manifest's primary, whichever the log
has. A run with a `kill` is a kill run, one with a `fence` a fence run.
The fault that starts the run is the line carrying `after-ack`: the kill
itself in a kill run; in a fence run a `link-down` (the partition the
system reacts to, which leads to the fence), a `freeze` (a hung
process on a primary whose links stay up, TASK-0072) or a `weather`
step (TASK-0128).

A **kept run** is one in which the primary keeps authority: the log has
no `kill` or `fence` of the primary and the manifest declares `expect
promoted none` (TASK-0067: a standby or the witness killed, a link the
system rides out, the primary cut from clients). Its kill is the fault,
the line carrying `after-ack` (any node or link: `kill <standby>`,
`link-down`, `freeze`): the instant the run is judged from. The rules
that speak of a killed primary (`kill-incomplete`,
`primary-emitted-after-kill`) do not apply to it; everything after the
fault is judged by the declared outcome, and a primary that serves is
the declared `expect serving primary`.

`seen-t` of an observed `promoted` bounds the promotion from above: the
node was promoted at or before it. The rig never takes a node's own report
that it promoted; only its frames on the wire or its QEMU's state.

How the rig produces the evidence:

- "Pull the power" cuts every link of the node first, then SIGKILLs its
  QEMU, then waits until the process is reaped (`dead`). The `link-down`
  lines therefore precede `kill`.
- A detection run (the standby decides promotion on a heartbeat timeout)
  pulls the power in another order, so that the kill is stamped before
  the heartbeats stop: the node's QEMU is frozen (SIGSTOP, every thread
  seen stopped), `kill` is stamped, the links are cut (`link-down`
  after `kill`), then QEMU is SIGKILLed and reaped (`dead`). A frozen
  QEMU emits nothing, so no guest frame of the node follows the stamp;
  its supervisor, which sends the heartbeats, lives until the cut.
- A fence cuts the node's switch ports; `fence` is logged once the cut
  took effect. A planted fence that cuts nothing logs `fence` but no
  `link-down`: the log records only cuts that happened. The fence agent
  (TASK-0066) runs in the switch namespace and reports each cut to the
  rig, which logs `link-down` per cut link (a link the fault already cut
  is cut, and logged, again) and then `fence`, before the agent confirms
  to the witness. So `fence` precedes the grant and any promotion it
  allows, and a promotion seen before it is the system's bug
  (`promoted-before-kill`), not the log's.
- In a detection run the witness also fences the primary the rig
  already killed (TASK-0092). That fence changes no authority, the kill
  did: the rig logs its cuts as `link-down` and the fence as `note
  fence-after-kill <node>`, so the kill stays the run's one authority
  change (`one-authority-change`). The checker therefore does not judge
  a promotion between the kill and that fence (a killed primary cannot
  emit); the rig checks in the run that the note precedes the RARP.
- A fence run's fault is a `link-down` (or a `freeze`) with `after-ack`
  stamped after the K-th client ack; steps the rig takes between that ack and the cut
  (holding the client, a delay on a link, waiting for the standby to
  commit an epoch) are `note` lines, and the checker ignores a delay: it
  judges delivered frames by cut windows only.
- `link-down` is stamped after the cut took effect, `link-up` before the
  link is restored, so a logged cut window lies inside the real one.
- Capture runs on the node side of each cut (between the node and the
  point where its links are cut), so frames a killed or fenced node still
  pushes out are captured even though the cut stops them.

### Rig log rules

A log that breaks one is INVALID `rig-log-inconsistent`, detail
`<rule> line <n>: <what>`, and nothing else is reported.

| rule | requirement |
|------|-------------|
| `time-order` | stamps never decrease |
| `unique-per-key` | at most one `kill`, `dead`, `fence`, `promoted` and `emitted-after-kill` per node, and one `first-reply-after-kill`; a duplicate is never resolved by "first wins" |
| `one-authority-change` | not both a `kill` and a `fence` of the primary |
| `one-trigger` | at most one line carries `after-ack` |
| `after-kill` | a rig `promoted` (the form without `seen-t`), `dead <primary>`, `emitted-after-kill` and the first reply's frame time are not before the kill. An observed `promoted` before the kill is not a log error but a system bug: FAIL `promoted-before-kill` |
| `reply-counted` | the node named in `first-reply-after-kill` has an `emitted-after-kill` of at least 1: it emitted at least that frame |

## Guest frames (`guest-frames`), version 1

Every frame with the guest's source MAC captured entering the switch from
a node's link, written by the rig after the captures stopped.

```
bennu-guest-frames 1
clock realtime
until <t>                     stamped before the captures were stopped:
                              every frame up to t is in the file
captured <link> <node>        one or more: a link captured, and its node
<t> <link> reply|other        a guest frame: `reply` is IPv4 to the
                              client, `other` anything else (ARP, RARP,
                              chatter)
```

`until` first, then the `captured` lines, then the frames in time order
(stamps never decrease). Captured links are unique, every frame names a
captured link, and every `captured` node must be a manifest node
(otherwise `bad-evidence`). A frame was emitted by the node of its link.

A frame is **delivered** unless its link was cut at its time: the link's
last `link-down` or `link-up` stamped at or before the frame (in log
order) is a `link-down`. A frame stamped exactly at a `link-down` is not
delivered, one exactly at a `link-up` is. Since a logged cut window lies
inside the real one, a frame near the edge of a cut may be counted
delivered although the cut dropped it, never the other way round: the
rules on delivered frames can give a false FAIL, not a false PASS.

The checker derives from it, for frames at or after the kill (a frame at
the kill instant counts as after it):

- captured per node (delivered or not): `primary-emitted-after-kill` in a
  kill run; frames a fenced node tried to send are information only;
- delivered per node: who emitted (`unpromoted-node-emitted`, `expect
  emitters`);
- the first delivered reply: the first reply after the kill
  (`reply-not-via-promoted`, `ack-before-reply-frame`);

and, over all delivered frames of the run, `two-emitters`.

## Query result (`query`), version 2

Written by `bennu-harness query`, which sends QUERY to the promoted node.

```
bennu-query 2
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

Printed by `bennu-harness check`; exit code 0 PASS, 1 FAIL, 2 INVALID.

```
bennu-verdict 2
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

"The kill" is the authority change (rig log): a `kill` or a `fence` of
the primary, or the fault of a kept run. The **judged node** is the node whose records are judged and
that must carry the first reply after the kill: with a declared outcome,
`expect serving` (none for `none`); otherwise the promoted node, if
exactly one was promoted. Version 3 rules read guest frames where version
2 read the capture summaries; both are named below.

INVALID (a precondition failed; the run proves nothing):

| code | when |
|------|------|
| `bad-evidence` | a file is missing, unreadable or malformed; a `promoted` node is not a manifest standby; a `captured` node is not a manifest node; or the query reports one ID more than once with one checksum (an honest server stores an ID once) |
| `client-log-inconsistent` | a client log rule is broken |
| `rig-log-inconsistent` | a rig log rule is broken |
| `nonce-mismatch` | client log nonce differs from the manifest's |
| `client-log-incomplete` | no `end` line |
| `client-connect-failed` | client ended `connect-failed` |
| `no-kill` | no `kill <primary>` and no `fence <primary>`, and not a kept run (no `expect promoted none`, or no line carrying `after-ack`); the detail names the missing kill whichever applies |
| `kill-trigger-mismatch` | the fault (kill run: the kill; fence run: the `link-down`, `freeze` or `weather` carrying `after-ack`, at or before the fence; kept run: the line carrying `after-ack`, which is the kill) has no `after-ack <seq>`; or `<seq>` is not K (the rig acts on the K-th ack, and seqs start at 1, so that ack is seq K); or the client log has no `ack <seq>` at or before the fault |
| `kill-incomplete` | kill run: no `dead <primary>`; or one of the primary's links does not end the log down. A fence run has no such precondition: whether the fence held is judged on delivered frames |
| `too-few-acks-before-kill` | fewer than K acks at or before the kill |
| `client-idle-after-kill` | client ended `done` with no ack after the kill |
| `no-capture-evidence` | v2: no `emitted-after-kill` for some manifest node; or an ack after the kill but no `first-reply-after-kill`. v3: a manifest node with no `captured` link; or an ack after the kill but no reply frame (delivered or not) at or after the kill. Either: a declared outcome with a version 2 rig log (no guest frames); or the manifest declares `expect protected` and the rig log has fewer than two `lease` lines |
| `ack-before-reply-frame` | the first ack after the kill is stamped before the first reply's frame time (v3: the first delivered reply): the client cannot receive a reply before the switch carried it, so that ack was a reply the capture did not attribute (e.g. one the primary sent before it died). Assumes the capture point is close to the client with no added delay on the path from it to the client, so a frame is captured before the client logs its ack; see Known gaps |
| `primary-emitted-after-kill` | kill run: the primary emitted frames after the kill (v3: captured, delivered or not): the kill did not take, whatever the frames were (a reply from the primary's node is this case) |
| `no-query-evidence` | a judged node, no query file |
| `query-wrong-node` | the query file names another node than the judged one (detail: `queried <q>, promoted <n>`, or `serving <n>` with a declared outcome) |
| `query-too-early` | the query started at or before the client's `end` or the kill |
| `capture-too-early` | the capture does not cover the query: v2: an `emitted-after-kill` or `first-reply-after-kill` line is stamped before the query's `done`; v3: guest frames' `until` is before it |
| `crash-point-not-reached` | the manifest names a crash point and no `note crash-point <name> epoch <E>` for that name is stamped at or before the kill; detail is the name. A kill that did not land at the point tests another point, so the run proves nothing about this one (never PASS) |

FAIL (preconditions held, the system broke a rule):

| code | when |
|------|------|
| `connection-reset` / `connection-closed` / `reply-timeout` / `protocol-error` / `connection-error` | client ended `reset` / `closed` / `timeout` / `protocol` / `io` |
| `promoted-before-kill` | an observed `promoted <node> <how> <seen-t>` with `seen-t` before the kill: the system promoted while the primary still held authority. Detail `<node> <how> at <seen-t>, kill at <t>` (`fence at` in a fence run). A frame at the kill instant is after it |
| `two-emitters` | v3: over the delivered guest frames of the whole run, a node emits again after another node emitted since its own previous frame (A, B, A): two nodes served the guest at once (PRD invariant 4). A single handover (A, then B) is not flagged. Detail `<a> <b> <a-t1> <b-t> <a-t2>`: `a` emitted at a-t1, `b` at b-t, `a` again at a-t2; the first such return only |
| `outcome-mismatch` | a declared outcome differs from the run: detail `promoted expected <x> observed <y>` or `emitters expected <x> observed <y>` or `protected expected <a> observed <b>` (`yes` or `no`), node lists sorted and space-separated, `none` for empty |
| `no-promoted-node` | no declared outcome; no `promoted` event |
| `multiple-promoted-nodes` | no declared outcome; more than one `promoted` event |
| `unpromoted-node-emitted` | no declared outcome; a standby other than the promoted node emitted frames after the kill (v3: delivered) (single authority) |
| `query-failed` | the judged node's query result is `error` |
| `missing-id` | an acknowledged ID (this run's nonce) is not among the judged node's records; detail is the ID. Records of other nonces never count |
| `checksum-mismatch` | the judged node holds an acknowledged ID with another checksum; or it holds any ID more than once with differing checksums (reported with the checksums sorted, whatever their order) |
| `reply-not-via-promoted` | the first reply after the kill (v3: delivered) came via another node than the judged one (detail `... promoted <n>`, or `serving <n>` with a declared outcome) |

PASS: no reason at all.

Information, not part of the verdict: in a version 3 run `bennu-harness
check` prints to stderr, per node, the guest frames captured at or after
the kill that were not delivered (`info undelivered-after-kill <node>
<n>`): what a fenced or cut node tried to send.

## Known gaps

- `ack-before-reply-frame` compares a client stamp with a capture stamp and
  assumes the capture point sits close to the client, with no added uplink
  delay (e.g. netem) between the capture and the client. The local rig
  meets this; the lab, with real links and a separate capture point, must
  revisit the rule (tolerance or capture placement).
- A rig `promoted` (no `seen-t`) before the kill stays INVALID
  (`after-kill`): the rig promoting early is a rig bug. An observed one is
  a FAIL. The checker does not cross-check a `rarp` promotion against the
  guest frames, and a `query-status` poll only bounds the promotion by its
  period: a promotion just before the kill that the poll sees after it
  passes. A self-promotion the rig never observes is not reported at all.
- A kept run judges emitters from its fault. An outage case declares
  `expect emitters none`, but an ack already on its way when the fault
  struck may still release one epoch just after it: the checker then
  sees the primary emit, a false FAIL `outcome-mismatch`, never a false
  PASS. The rig closes that window: in its outage cases the client
  holds after ack K and is released only once the fault took effect, so
  no reply is in flight at it (seen once in a gate before the hold: an
  ack that crossed 0.8 ms before the cut released a reply 1 ms after it).
- A kept run needs `expect promoted none`. A fault the system should
  ride out but that has no declared outcome is still INVALID `no-kill`.
- Delivered frames trust the rig log's cut windows: a rig that logs a cut
  it did not make hides the frames it lets through (the planted no-op
  kill is still INVALID through `primary-emitted-after-kill`, which counts
  captured frames). A client that got replies while the log says nothing
  was delivered is not flagged.
- `two-emitters` cannot tell a deliberate move back to an earlier node
  from a second emitter; no scenario does that.
- The checker trusts the rig's capture and its choice of the node to
  query; on the local rig the guest keeps one IP on either node, so only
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
`bennu-harness gate-check --run DIR` from `DIR/gate.log`, `DIR/frames` and,
when present, `DIR/acks` alone. Versions: gate log 1, gate frames 1, gate
acks 1, gate verdict 1. Common rules as above.

Two gates write this evidence (TASK-0050): `sch_plug` on the gated node's
uplink, or QEMU's epoch-tagged queue (`filter-bennu`, PRD open decision 1)
on the guest's netdev, with `sch_plug` on the uplink only observing
(opened for good when installed: it never holds a frame). Where a line
means something different for the queue, it says so.

### Gate log (`gate.log`), version 1

```
bennu-gate-log 1
clock realtime
node <node>                  node whose uplink carries the gate
limit <bytes>                sch_plug byte limit
<t> install                  plug installed (starts blocked); first event
                             queue: once filter-bennu holds
<t> inflight <K>             optional, at most once, right after install:
                             the supervisor keeps up to K closed epochs
                             unreleased (PoC-G, queue only); without it, K=1
<t> hold                     optional, at most once before an `open`, once
                             after each (queue only): the queue was
                             installed passing frames, or opened, and holds
                             from here on (stamped once QEMU switched it
                             on); without it, the gate holds from install
<t> stop <E>                 guest stopped: end of epoch E's running window
<t> block <E>                after `plug block` returned: epoch E closed
                             queue: after the `x-bennu-cut` that closed E
                             returned (the cut closes the epoch)
<t> cont <E>                 stamped just before the guest resumes
<t> ack <E>                  the supervisor got the standby's ack of epoch E
<t> release <E>              stamped just before `plug release` of E
                             queue: before `x-bennu-release` of E
<t> open                     before `plug release_indefinite`; last event,
                             or followed by `hold` (re-protection); closes
                             the filling epoch E, whose end it is (as
                             `cont E` ends a cut's epoch)
                             queue: before switching `filter-bennu` off,
                             logged only if it held; the switch releases
                             and closes the filling epoch
```

Epochs start at 1 and go up by one. A frame belongs to epoch E if it was
first seen at the emitter after the end of epoch E-1 and not after the
end of E, an epoch's end being its `cont`, or the `open` that closed it
(a frame stamped exactly at `cont E` is epoch E: the stamp precedes the
resume). Frames after the last end belong to the epoch after it. `cont`, not
`stop`, is the boundary: a frame sent before the stop may be seen at the
emitter after it and still be counted into epoch E by the gate.

**Unprotected frames (TASK-0135).** With `hold`, a frame of epoch 1
first seen at the emitter strictly before the `hold` stamp left before
any standby held a generation: nothing could fail over to, so no
checkpoint has to cover it, and it may reach the switch at any time.
The supervisor switches the queue on just before its first cut, so
the guest's output flows through the seed and is held from the first
protected cut on. Only epoch 1 is excused: a `hold` logged after
`cont 1` leaves every later epoch's frames judged as usual, so a queue
that stays open past the first cut gives `early-frame`. Unprotected
frames count in `emitted` and `at-switch` only; they are never early,
missing or held, and never make a run non-vacuous.

**Re-protection (TASK-0138, TASK-0168).** A mode switch of the queue
is an epoch boundary, so its released watermark only rises: `open` (the
primary went sole holder, PRD decision 15) closes the filling epoch E
and lets out every frame of the epochs up to E for good: such an epoch
needs no ack, and a later block does not count it as in flight. A
`hold` after it starts a new protected stretch for a new standby in
the epoch F = E+1 that filled while the queue passed, and the stretch's
first cut closes F; a first cut that closes E again is `bad-evidence`
(the epoch was let out). Frames of F first seen strictly before that
`hold` left while the queue passed: they are unprotected, as epoch 1's
before the first `hold`. With no `hold` after it, an `open` lets out
the frames of F too. From the `hold` on, every frame waits for its epoch's
ack, which the gate oracle takes from every standby's receiver log of
the run.

### Gate frames (`frames`), version 1

```
bennu-gate-frames 1
clock realtime
<t> emit <id> <desc>         seen where the guest's frames enter the node
                             (its tap), before the gate; queue: seen by
                             QEMU's filter-dump on the guest's netdev ahead
                             of filter-bennu, stamped with the host's real
                             time in microseconds
<t> switch <id> <desc>       seen entering the switch from the gated uplink
```

`id`: 16 lowercase hex, FNV-1a 64 of the captured bytes (the gate forwards
frames unchanged). The k-th `emit` of an id pairs with its k-th `switch`,
each side in time order. Frames stamped before `install` are ignored.
`desc` is free text for humans.

### Gate acks (`acks`), version 1

```
bennu-gate-acks 1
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
bennu-gate-verdict 1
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
| `bad-evidence` | INVALID | a file is missing or malformed; time goes back; install not first; `inflight` anywhere but right after install, or K below 1; `hold` twice without an `open` between; an event after open but `hold`; epochs out of sequence or a step given twice; `stop E` while epoch E-1 never resumed; `ack`/`release` before `block` of that epoch; a frame at the switch before its emission. Reported alone |
| `vacuous` | INVALID | no other reason, and no frame of an acked epoch reached the switch: the run cannot show the gate |
| `release-before-ack` | FAIL | `release E` with no `ack E` before it |
| `second-block-in-flight` | FAIL | `block E` while epoch E-K was not released, K from `inflight` (1 without it: sch_plug keeps one closed-epoch count) |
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
