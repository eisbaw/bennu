<p align="center"><img src="docs/bennu-logo.svg" alt="Bennu" width="480"></p>

[![Status: v0.2 experimental](https://img.shields.io/badge/status-v0.2_experimental-orange)](#status) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE) [![Rust](https://img.shields.io/badge/built_with-Rust-b7410e?logo=rust)](Cargo.toml) [![QEMU fork](https://img.shields.io/badge/QEMU%2FKVM-fork-ff6600?logo=qemu&logoColor=white)](qemu-patches) [![Nix flake](https://img.shields.io/badge/Nix-flake-5277c3?logo=nixos&logoColor=white)](flake.nix)

**Bennu is [Remus](https://www.usenix.org/legacy/event/nsdi08/tech/full_papers/cully/cully.pdf), but for QEMU/KVM.** A protected VM runs on a primary host. A paused copy on a standby host is brought up to date many times a second, and nothing the guest sends leaves the host until the standby holds the checkpoint that produced it. When the primary dies, the standby resumes from that checkpoint. Clients see a pause of tens of milliseconds, not a lost transaction or a broken TCP connection.

Failover systems readily trade correctness for speed without saying so: a reply that leaves before its state is replicated, or a standby that promotes while the old primary still serves. Bennu turns its rules into checks, and the test suite carries a planted bug for each one to show the check catches it:

- **Output commit.** A packet leaves only after the standby has acknowledged the checkpoint it belongs to.
- **One emitter.** The standby takes over only with the witness's grant, and the witness fences the old primary before it grants.
- **Durable terms.** A restarted witness never grants a term twice. A restarted node never boots a fresh guest over state the other node holds.
- **Available when unprotected.** A primary that loses its standby keeps serving (after 1 s by default) and re-protects when a standby returns.

Pure Rust around a small QEMU fork. No kernel module, no shared storage, no cluster manager.

![Current design: the primary's QEMU fork cuts checkpoints and gates output; the standby receives and applies them to a paused QEMU; a witness holds the lease and fences; failover timeline](docs/poc-figures/bennu-current-design.svg)

## Status

**v0.2, experimental.** Everything runs and is tested on one Linux host, with network namespaces standing in for the three machines. Nothing has run on two physical hosts yet, and guests are RAM-only. See [Known limits](#known-limits).

## Quick start

Needs Linux with `/dev/kvm`, user namespaces, and Nix with flakes. Run a failover inside the dev shell: the primary is cut off mid-run, the witness fences it and grants the standby, and a checker judges the run from its logs.

```bash
nix develop
just qemu-bin guest                 # build the QEMU fork and the RAM-only test guest
cargo build --workspace --locked
QEMU_BIN=$PWD/build/qemu/qemu-system-x86_64 BENNU_GUEST=$PWD/result-guest \
  target/debug/bennu-rig scenario fence-partition --out /tmp/bennu-demo
```

Real output from this host, trimmed at "…":

```console
bennu-rig: fence-partition: fault on ack 12 at 1797403708114885313
bennu-rig: fence-partition: client exit status: 0
…
bennu-rig: fence-partition: checker says PASS [], as acceptance/journey.expected wants; artifacts complete
bennu-rig: fence-partition: timing
fault-to-detected-ms 63.2
fault-to-fenced-ms 52.2
fault-to-granted-ms 63.1
fault-to-promoted-rarp-ms 79.6
…
bennu-rig: witness restart: lease term 2 holder standby restored; a second term 2 for primary refused
bennu-rig: scenario fence-partition: ok
```

Everything the run wrote (logs, packet captures, the lease, the verdict) is in `/tmp/bennu-demo`. `just replay /tmp/bennu-demo` re-judges it from those files alone. `just e2e` runs the whole suite, planted bugs included, in about 3.5–5 minutes on an idle host.

## How it works

- **Fused cut** (`x-bennu-cut`, in the fork). One command stops the guest, saves device state, collects the pages dirtied since the last cut and resumes the guest: a pause of a few milliseconds.
- **Output gate** (`filter-bennu`, in the fork). Every outgoing frame is tagged with its checkpoint and released once the standby acknowledges that checkpoint. When the queue is full, new packets are dropped and TCP retransmits them.
- **When to cut.** As soon as output is waiting, plus a background cut after 1 s of silence.
- **Standby.** It commits each batch, acknowledges it, then applies it to a paused QEMU. On the rig, a packet journal copies client traffic, so replies can be re-sent right after failover instead of waiting for TCP. The node agent does not run it yet (it needs the client's traffic mirrored to the standby), so a client frame lost with the primary costs the client's retransmit, about 200 ms.
- **Witness and fence.** A third node holds the lease (term, holder). The standby claims when its heartbeat detector and a kernel ping both find the primary silent, or at once when the primary reports its QEMU gone. The witness grants only if it too has stopped hearing the primary, and only after it has fenced the primary.
- **Pages.** Raw on a local link. XOR against the last sent copy plus lz4 on a real network.

The decisions and why are in [PRD.md](PRD.md); the measured alternatives that were pruned are in [eval/comparison.md](eval/comparison.md).

## Numbers at v0.2

One shared host, about 3 runs per cell, as min–max ranges. The details are in [eval/comparison.md](eval/comparison.md).

| | |
|---|---|
| Guest pause per checkpoint | 2.4–3.0 ms (transactions), 2.7–7 ms (key-value), about 9–12 ms at 8 GiB |
| Extra delay on each reply, clear link (median) | 2.6–5.3 ms |
| Failover, primary host lost → standby promoted | about 61–74 ms |
| Failover, primary's QEMU dies → standby promoted | 39–82 ms |
| Failover → client's next reply, with the packet journal | 77–91 ms (primary isolated); 22–36 ms (QEMU dies, load 10–24) |
| Failover → client's next reply, without the journal, a client frame lost | about 220 ms: the client's retransmit |
| Back to protected after losing the standby | about 1.6–2.3 s |
| Replication bandwidth with XOR + lz4 | 0.3–1 MB/s on the test workloads |
| Replication through WireGuard | no measurable change on the rig |
| Guest throughput lost, CPU-bound benchmark (load 16–21) | none measurable at one background cut a second; 10–15 % at 20 cuts/s |
| Guest throughput lost, benchmark rewriting 64 MiB–2 GiB nonstop (default policy, load 11–22) | 0–13 % (64 MiB), 32–34 % (512 MiB), 13–30 % (2 GiB); stopped 1–8 % of the time in cuts of 9–17 ms, 68–91 ms, 0.2–0.3 s; 67–450 MB/s replicated, raw |

Compared with the Remus paper (2008 hardware): it ran at 25 ms epochs, achieved 43–100 ms under load, and took about 1 s to fail over. Bennu cuts on output instead of on a timer. Not yet measured: anything on two physical hosts. A guest that rewrites hundreds of MiB between cuts holds its output for a second or more per batch (512 MiB: about 1 s; 2 GiB: 4–7 s).

## Install

`nix build .#bennu` builds the shipping package: the `bennu` binary (node agent and witness, without the test rig's planted bugs), the fork's QEMU and two systemd units, `bennu-node` and `bennu-witness`. `nix copy` takes it to a host. [docs/install.md](docs/install.md) covers the units, the WireGuard mesh and source filter the hosts need, and `bennu status`.

## Layout

```
PRD.md, TESTING.md        goal, invariants, decisions; what passing means
Justfile                  every command (`just` lists them)
qemu/                     QEMU fork (submodule, branch `bennu` on qemu-bennu.git)
crates/bennu-rig          supervisor, receiver, witness, fence, node agent, test rig
crates/bennu-harness      checker that judges a run from its logs
crates/bennu-wire         batch wire format
crates/bennu-pagecodec    page encodings (raw, XOR + lz4)
crates/bennu-guest        programs that run inside the test guest
acceptance/               expected outcomes and log formats (FORMATS.md)
eval/comparison.md        measured results and pruning verdicts
hyp/                      hypotheses and evidence (hyp CLI)
backlog/                  tasks (backlog CLI)
```

## Development

```bash
nix develop                # dev shell; run every recipe inside it
just test                  # unit and integration tests
just e2e                   # the commit gate: tests plus every journey on the rig
just lint                  # Nix, shell, Rust format and clippy, QEMU checkpatch
just eval-table            # measurement table
just weather               # network weather matrix (loss, bursts, outages)
just reprotect             # repeated failover and re-protection
just release-check         # the shipping package holds no planted bug
just units-test            # the systemd units in a NixOS VM
```

Work is tracked for humans and coding agents alike. Read [PRD.md](PRD.md) first, then [TESTING.md](TESTING.md). Tasks with acceptance criteria live in `backlog/` ([backlog.md](https://github.com/MrLesk/Backlog.md)). Hunches, suspected bugs and their falsification criteria live in `hyp/` ([hyp](https://github.com/eisbaw/hyp)). Each fix comes with a test that fails without it.

## Known limits

- One host only: every node shares one kernel and CPU pool, so the timings are not from real NICs.
- RAM-only guests, one NIC, one standby.
- A guest that rewrites hundreds of MiB between cuts holds its replies for the whole batch: about 1 s per 512 MiB on the rig. Nothing throttles the guest yet (TASK-0185).
- Real fencing (power control) isn't built yet; the witness's fence agent is the rig's. Lab hardware is the next step.
- The protocols are unauthenticated. Link security is the hosts' WireGuard mesh plus a source filter, shown on the rig. The package doesn't set them up, keys are static, and the fence agent's link isn't covered.
- Stock QEMU can't load the fork's checkpoint stream.
- A failed self-check degrades the primary to unprotected instead of stopping it. Only the stall watchdog does this so far.

## When not to use Bennu

Bennu protects one VM against the loss of its host, with no lost output. It is the wrong tool for:
- planned moves (use live migration);
- surviving a bug inside the guest (the standby replays the same state);
- disk-backed guests, for now;
- workloads that can't spare a few milliseconds of extra delay on each reply;
- anything that needs a supported product today.

## Documentation

- [PRD.md](PRD.md): goal, invariants, decisions and the MVP checklist.
- [TESTING.md](TESTING.md): what counts as passing, the gates, and why planted bugs.
- [acceptance/FORMATS.md](acceptance/FORMATS.md): run artifacts and log formats the checker reads.
- [eval/comparison.md](eval/comparison.md): every measured design, with its numbers and verdict.
- [docs/install.md](docs/install.md): the shipping package on hosts.
- [docs/prior-art.md](docs/prior-art.md): Remus, COLO and others, with the mechanisms borrowed and traps avoided.
- [docs/poc-figures/](docs/poc-figures/): figures of each proof of concept.

## License

MIT, see [LICENSE](LICENSE). The QEMU fork in `qemu/` keeps QEMU's own licenses (GPL-2.0 and others; see `qemu/COPYING` and `qemu/LICENSE`).
