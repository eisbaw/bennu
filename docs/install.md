# Installing Bennu on hosts

Experimental: nothing has run on two physical hosts yet. See the
[README](../README.md) for status and limits.

## The package

The shipping package is `bennu` (node agent, witness and the roles the
node runs, built without the test rig's fault plants), the fork's QEMU
without plants, and two systemd units:

```
nix build .#bennu                                  # result/bin/bennu, result/bin/qemu-system-x86_64
nix copy --to ssh://root@HOST .#bennu              # the whole closure to a host
ssh root@HOST nix-env -p /nix/var/nix/profiles/bennu --set $(nix path-info .#bennu)
```

## systemd units

On the host, link the unit you need from
`/nix/var/nix/profiles/bennu/lib/systemd/system/` into `/etc/systemd/system/`:

- `bennu-node.service` on each data host: `bennu node --config
  /etc/bennu/node.conf` (the format is in `crates/bennu-rig/src/node.rs`;
  its `qemu-arg` lines name the packaged QEMU). It restarts on failure
  after 5 s. A node boots a fresh guest only once, recorded in
  `<dir>/node-<name>.booted`: restarted, it comes back as a standby and
  the other node, which holds the guest's state, takes over. To start
  over with a fresh guest after both nodes lost it, move that file away.
  `uplink <interface>` names the host's link to the clients: a primary
  whose carrier there is down for 50 ms steps down and says so in its
  heartbeats, so the
  standby takes over, and the witness grants a standby only while its
  own uplink has carrier. A dead switch beyond a live link is not seen.
  The unit sets `BENNU_HEARTBEAT_RTPRIO=10`: the heartbeat senders and
  the standby's failure detector, and only those threads, run
  `SCHED_FIFO` 10, so ordinary CPU load cannot delay a heartbeat past
  the detector's timeout (a sender blocked in the kernel still can).
  The node runs as root; on a kernel with `CONFIG_RT_GROUP_SCHED` the
  unit's cgroup needs a real-time budget, or the node fails at start
  naming the thread.
- `bennu-witness.service` on the third host: `bennu witness
  $BENNU_WITNESS_ARGS` from `/etc/bennu/witness.env`; its lease lives in
  `/var/lib/bennu`.

## Link security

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

## Checking a node

`bennu status --config /etc/bennu/node.conf` prints the node's role,
term, phase and newest acknowledged checkpoint with its age; it exits 1
when a primary is unprotected, seeding or degraded.

`just release-check` shows the package holds no plant, and `just
units-test` runs both units under systemd in a NixOS VM. In the rig the
same node agent is `bennu-rig node --config FILE`.
