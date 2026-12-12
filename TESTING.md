# Testing and grounding

How this project knows it is wrong. Read [PRD.md](PRD.md) first: invariants,
metrics and the test layers are defined there; this file says what counts as
passing and how each check is shown to bite.

## Acceptance signal

The one end-to-end check that means "it works":

> A client holds one TCP connection to the guest and issues numbered
> transactions; the guest `fsync`s each before replying. The primary is killed
> (local rig: `SIGKILL`; lab: power pull) at a seeded point. The **same
> connection** gets its next successful reply from the promoted standby, and
> **every transaction ID the client saw acknowledged** is present in the
> promoted guest's data.

Pass/fail is decided by the client's own log, not by anything QEMU reports.
Latency (failure → next reply) is recorded on every run; the sub-second target
is judged only on lab runs.

## Good vs bad, observable

| Good | Bad (a test must fail) |
|---|---|
| Every client-acknowledged transaction survives failover. | Any acknowledged ID missing after promotion. |
| Restored checkpoint equals an independent capture at the same boundary: all RAM, CPU/device state, logical disk. | Any byte differs, even if the guest boots and serves. |
| After a crash at any named crash point, the standby activates a whole generation (old or new). | Standby refuses to start, or starts with mixed state. |
| At most one host emits guest traffic at any time. | Client-side or switch-side capture sees packets from both. |
| A failing run reproduces from its saved seed. | Same seed, different outcome (flaky test = bug in rig or system). |

## Negative feedback (gates)

| Gate | Runs | Blocks |
|---|---|---|
| `just lint` | every commit | commit |
| `just test` (unit + single-host integration) | every commit | commit |
| `just e2e` (local namespace rig, simulated failover) | every commit | commit |
| Lab runs | nightly / milestone | milestone |

Recipe names become authoritative once the Justfile exists.

## Prove the check bites

A check that has never failed has not been shown to work. Each oracle or
gate is introduced together with a deliberately broken input it must reject:

- Rig: a "system" that always loses the last acknowledged transaction must
  fail the acceptance signal.
- Full-state comparison: a single flipped byte in restored RAM, and a
  differing device field, must each be reported with location.
- Split-brain detector: two emitters during a replication-only partition must
  be flagged.
- Planted bugs from PRD "Test methodology" (early release, DMA bypass,
  unfenced promotion) are added as the corresponding code exists.

Planted-bug fixtures are kept in the repo and run with the gate, so a later
change that blinds an oracle fails loudly.

## Wave 1 scope

Wave 1 builds infrastructure and runs spikes; it implements no checkpoint
protocol. Its grounding is therefore about the rig and oracles themselves:

- The local rig can start isolated nodes, cut each link independently and
  kill a node, from a seed, reproducibly.
- The client/acceptance harness detects a lost acknowledged transaction
  (proven with a fake system that loses one).
- Spikes end in a written finding with evidence (commands, logs, numbers),
  not an opinion.

## Lessons by wave

(Appended by each wave's re-plan task.)
