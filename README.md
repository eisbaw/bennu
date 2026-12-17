<p align="center"><img src="docs/bennu-logo.svg" alt="Bennu" width="480"></p>

[![Status: v0.2 experimental](https://img.shields.io/badge/status-v0.2_experimental-orange)](#status) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE) [![Rust](https://img.shields.io/badge/built_with-Rust-b7410e?logo=rust)](Cargo.toml) [![QEMU fork](https://img.shields.io/badge/QEMU%2FKVM-fork-ff6600?logo=qemu&logoColor=white)](qemu-patches) [![Nix flake](https://img.shields.io/badge/Nix-flake-5277c3?logo=nixos&logoColor=white)](flake.nix)

**Bennu keeps a QEMU/KVM virtual machine running when its host dies, without losing a single reply its clients already saw.**

A second host holds an up-to-date paused copy of the VM. If the first host loses power, crashes, or drops off the network, the copy takes over within tens of milliseconds. Clients see a short pause. Their TCP connections stay open, and no transaction they were told succeeded is lost.

The guest needs no changes: no clustering software, no shared storage, no replicated database. Any program in the VM is protected as it is. This is the idea of [Remus](https://www.usenix.org/legacy/event/nsdi08/tech/full_papers/cully/cully.pdf) (Xen, 2008), rebuilt for QEMU/KVM in Rust around a small QEMU fork.

## How it works

![Primary cuts checkpoints and holds output; the standby receives and applies them; a witness holds the lease and fences; failover timeline](docs/poc-figures/bennu-current-design.svg)

Three machines: a **primary** that runs the VM, a **standby** with a paused copy, and a small **witness** that decides who is in charge.

1. **Checkpoint often.** Whenever the VM wants to send a packet, the primary pauses it for a few milliseconds, collects the memory pages that changed since the last checkpoint, and lets it run on. The changed pages go to the standby.
2. **Hold output until it is safe.** The packet waits on the primary until the standby confirms it has the checkpoint the packet came from. So anything a client receives is already on the standby. This rule is what makes failover lossless.
3. **Detect and fence.** The standby and the witness both watch the primary. When the primary goes silent, the standby asks the witness to take over. The witness first cuts off the old primary (fencing), then grants the takeover. Two VMs never talk to clients at once.
4. **Resume.** The standby applies its last checkpoint, starts the VM, and tells the network where the VM now lives. Clients carry on.
5. **Keep serving when alone.** If the standby is lost instead, the primary keeps serving unprotected after 1 s, and protects the VM again when a standby comes back.

Each of these rules has an automatic check, and the test suite plants a bug for every rule to prove its check catches it. The decisions and their reasons are in [PRD.md](PRD.md).

## Numbers

Measured on one shared host with network namespaces standing in for the three machines (min–max over about 3 runs). Details in [eval/comparison.md](eval/comparison.md).

| | |
|---|---|
| Guest pause per checkpoint | about 2–7 ms for typical services |
| Extra delay on each reply | about 3–5 ms (median) |
| Failover: primary lost → standby running | about 40–80 ms |
| Failover: primary lost → client's next reply | about 20–90 ms with the packet journal; about 220 ms without it (TCP retransmit) |
| Failover: primary cut off from its clients → client's next reply | about 75 ms |
| Back to protected after losing the standby | about 2 s |
| Replication bandwidth (compressed) | 0.3–1 MB/s on the test services |
| Guest throughput lost | none measurable for CPU-bound work; 0–34 % for a guest rewriting 64 MiB–2 GiB of memory nonstop |

For comparison, the Remus paper failed over in about 1 s.

## Status

**v0.2, experimental.** Everything runs and is tested on one Linux host. Nothing has run on two physical hosts yet, and real fencing (power control) is not built. See [Known limits](#known-limits).

## When to use Bennu

- A single VM runs a stateful service (a database, a queue, a legacy app) that you cannot or will not make highly available yourself.
- Losing the host must not lose acknowledged work or drop client connections.
- You can spare a few milliseconds on each reply, and you have a second host and a small third machine for the witness.

## When not to use Bennu

- Planned moves: use live migration.
- Bugs inside the guest: the standby replays the same state, bug included.
- Disk-backed guests, for now (guests are RAM-only).
- Workloads that cannot spare a few milliseconds per reply, or that rewrite hundreds of MiB of memory between replies (their output is held for a second or more).
- Anything that needs a supported product today.

## Quick start

Needs Linux with `/dev/kvm`, user namespaces, and Nix with flakes. This runs a failover on one machine: the primary is cut off mid-run, the witness fences it, the standby takes over, and a checker judges the run from its logs.

```bash
nix develop
just qemu-bin guest                 # build the QEMU fork and the test guest
cargo build --workspace --locked
QEMU_BIN=$PWD/build/qemu/qemu-system-x86_64 BENNU_GUEST=$PWD/result-guest \
  target/debug/bennu-rig scenario fence-partition --out /tmp/bennu-demo
```

It ends with `checker says PASS` and timings such as `fault-to-promoted-rarp-ms 79.6`. Everything the run wrote is in `/tmp/bennu-demo`; `just replay /tmp/bennu-demo` re-judges it. `just e2e` runs the whole suite, planted bugs included, in about 4–5 minutes.

## Install

`nix build .#bennu` builds the package: the `bennu` binary (node agent and witness), the forked QEMU, and the systemd units `bennu-node` and `bennu-witness`. [docs/install.md](docs/install.md) covers the units, the WireGuard mesh and packet filter the hosts need, and `bennu status`.

## Known limits

- Tested on one host only; timings are not from real network cards.
- RAM-only guests, one network card, one standby.
- No real fencing yet; the witness uses the test rig's fence agent.
- The protocols are unauthenticated. Hosts need the WireGuard mesh and packet filter from [docs/install.md](docs/install.md).
- Stock QEMU cannot load the fork's checkpoints.

## Development

```bash
nix develop        # dev shell; run every recipe inside it
just test          # unit and integration tests
just e2e           # the commit gate: tests plus every scenario on the rig
just lint          # format, clippy, Nix, shell, QEMU checkpatch
just eval-table    # measurement table
```

Read [PRD.md](PRD.md) first, then [TESTING.md](TESTING.md). Tasks live in `backlog/` ([backlog.md](https://github.com/MrLesk/Backlog.md)); hypotheses and suspected bugs in `hyp/` ([hyp](https://github.com/eisbaw/hyp)). Each fix comes with a test that fails without it.

| Path | What |
|---|---|
| `qemu/` | the QEMU fork (submodule, branch `bennu`) |
| `crates/bennu-rig` | supervisor, standby receiver, witness, fencing, node agent, test rig |
| `crates/bennu-harness` | the checker that judges a run from its logs |
| `crates/bennu-wire`, `crates/bennu-pagecodec` | checkpoint wire format and page compression |
| `acceptance/` | expected outcomes and log formats |
| `eval/comparison.md` | every measured design, with numbers and verdicts |

## Documentation

- [PRD.md](PRD.md): goal, rules, decisions.
- [TESTING.md](TESTING.md): what counts as passing, and why planted bugs.
- [eval/comparison.md](eval/comparison.md): the designs that were measured and pruned.
- [docs/install.md](docs/install.md): installing on hosts.
- [docs/prior-art.md](docs/prior-art.md): Remus, COLO and others.

## License

MIT, see [LICENSE](LICENSE). The QEMU fork in `qemu/` keeps QEMU's own licenses (GPL-2.0 and others; see `qemu/COPYING` and `qemu/LICENSE`).
