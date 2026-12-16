<p align="center"><img src="docs/bennu-logo.svg" alt="Bennu" width="480"></p>

# Bennu

Continuous checkpoint failover for QEMU/KVM virtual machines, in the
spirit of Remus (Cully et al., NSDI '08). A protected VM runs on a
primary host; its memory and device state are checkpointed to a paused
standby many times a second, and every packet the guest sends is held
until the standby has confirmed the checkpoint it belongs to. If the
primary dies, the standby resumes from that checkpoint and clients see
no lost transactions and no broken TCP connections.

Status: **v0.1, experimental.** Everything runs and is tested on one
host with network namespaces standing in for machines. Nothing has run
on two physical hosts yet. See [PRD.md](PRD.md) for goals, invariants
and decisions; [TESTING.md](TESTING.md) for what counts as passing.

## How it works

- **Fused cut** (`x-bennu-cut`, in our QEMU fork): one command stops the
  guest, saves device state, collects the pages dirtied since the last
  cut, and resumes it.
- **Output gate** (`filter-bennu`, in the fork): every outgoing frame is
  tagged with its checkpoint and released only once the standby has
  acknowledged that checkpoint.
- **When to cut:** as soon as the guest has output waiting, plus a
  background cut after 1 s of silence.
- **Standby:** a receiver commits each batch, acknowledges it, then
  applies it to a paused QEMU. A packet journal copies client traffic so
  replies can be re-sent after failover without waiting for TCP.
- **Witness and fence:** a third node holds the lease (term, holder).
  The standby takes over only when its own detector, a kernel ping and
  the witness all agree the primary is gone, and the old primary is
  fenced first. If the replication link fails but the primary is
  healthy, the primary goes on serving unprotected (default after 1 s)
  instead of freezing, and re-protects when a standby returns.
- **Pages:** raw on a local link; XOR against the last sent version plus
  lz4 on a real network.

A diagram of the current design is in
[docs/poc-figures/bennu-current-design.svg](docs/poc-figures/bennu-current-design.svg).

## Numbers at v0.1

Single shared host, about 3 runs per cell, ranges are min..max. Details
and earlier rows are in [eval/comparison.md](eval/comparison.md).

| | |
|---|---|
| Guest pause per checkpoint | 2.4-3.0 ms (transactions), 2.7-7 ms (key-value), about 9-12 ms at 8 GiB |
| Extra delay on each reply, clear link (median) | 2.6-5.3 ms |
| Failover, kill -> promoted | about 61-74 ms |
| Failover, kill -> client's next reply | 77-91 ms with the packet journal |
| Back to protected after losing the standby or a failover | about 2.2 s |
| Replication bandwidth with XOR + lz4 | 0.3-1 MB/s on the test workloads |

Not yet measured: guest throughput overhead on a CPU- and memory-heavy
benchmark, anything on two physical hosts, guests with disks (the MVP is
RAM-only).

## Layout

```
PRD.md, TESTING.md   goal, invariants, decisions; what passing means
Justfile             every command (run `just` to list)
qemu/                QEMU fork (submodule, branch `bennu` on qemu-bennu.git)
crates/bennu-rig     supervisor, receiver, witness, fence, node agent, test rig
crates/bennu-harness checker that judges a run from its logs
crates/bennu-wire    batch wire format
crates/bennu-pagecodec  page encodings (raw, XOR + lz4)
crates/bennu-guest   programs that run inside the test guest
acceptance/          expected outcomes and log formats (FORMATS.md)
eval/comparison.md   measured results and pruning verdicts
hyp/                 hypotheses and evidence (hyp CLI)
backlog/             tasks (backlog CLI)
```

## Build and test

Requires Nix with flakes and a Linux host with KVM.

```
nix develop             # dev shell
just qemu-bin           # build the QEMU fork
just guest              # build the RAM-only test guest
just test               # unit and integration tests
just e2e                # full end-to-end suite (about 8-10 minutes)
just eval-table         # measurement table
just weather            # network weather matrix (loss, bursts, outages)
just reprotect          # repeated failover and re-protection
```

## Install (shipping package)

The shipping package is `bennu` (node agent, witness and the roles the
node runs, built without the test rig's fault plants), the fork's QEMU
without plants, and two systemd units:

```
nix build .#bennu                                  # result/bin/bennu, result/bin/qemu-system-x86_64
nix copy --to ssh://root@HOST .#bennu              # the whole closure to a host
ssh root@HOST nix-env -p /nix/var/nix/profiles/bennu --set $(nix path-info .#bennu)
```

On the host, link the unit you need from
`/nix/var/nix/profiles/bennu/lib/systemd/system/` into `/etc/systemd/system/`:

- `bennu-node.service` on each data host: `bennu node --config
  /etc/bennu/node.conf` (the format is in `crates/bennu-rig/src/node.rs`;
  its `qemu-arg` lines name the packaged QEMU). It restarts on failure
  after 5 s. A node boots a fresh guest only once, recorded in
  `<dir>/node-<name>.booted`: restarted, it comes back as a standby and
  the other node, which holds the guest's state, takes over. To start
  over with a fresh guest after both nodes lost it, move that file away.
- `bennu-witness.service` on the third host: `bennu witness
  $BENNU_WITNESS_ARGS` from `/etc/bennu/witness.env`; its lease lives in
  `/var/lib/bennu`.

Link security is the hosts' job: put both data hosts and the witness on
one WireGuard mesh (static keys), give every address in `node.conf`
(`listen`, `peer`, `heartbeat`, `peer-heartbeat`, `probe`, `witness`)
and the witness's `--listen` as a tunnel address, and on each of the
three hosts drop packets for a tunnel address that did not come out of
the tunnel (Linux accepts them on any interface otherwise):

```
nft add table inet bennu-tunnel
nft add chain inet bennu-tunnel input '{ type filter hook input priority 0; policy accept; }'
nft add rule inet bennu-tunnel input ip daddr 10.0.4.0/24 iifname != '{ "wg0", "lo" }' counter drop
```

with your tunnel's subnet and interface. The rig runs exactly this
(`crates/bennu-rig/src/tunnel.rs`); its `forge-*` checks show a forged
heartbeat, claim or batch ack from a clear segment unheard with the rule
and accepted without it.

`bennu status --config /etc/bennu/node.conf` prints the node's role,
term, phase and newest acknowledged checkpoint with its age; it exits 1
when a primary is unprotected, seeding or degraded.

`just release-check` shows the package holds no plant, and `just
units-test` runs both units under systemd in a NixOS VM. In the rig the
same node agent is `bennu-rig node --config FILE`.

## Known limits

- Single host only: all nodes share one kernel and CPU pool.
- RAM-only guests, one NIC, one standby.
- The protocols themselves are unauthenticated. Link security is the
  hosts' WireGuard tunnel (see below), shown on the rig only: the
  shipping package does not set up the tunnel or its filter, keys are
  static, and the fence agent's link is not covered.
- The fork's checkpoint stream is not loadable by stock QEMU.
- Real fencing (power control) is not built yet: the witness's fence
  agent is the rig's.
