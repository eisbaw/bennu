//! Rig self-test scenarios, run inside the holder (one per holder). Each
//! returns `Ok` only if every check held, judged by traffic and captures,
//! never by reading back configuration.

use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::manifest::Manifest;
use bennu_harness::rig_log::RigEvent;
use bennu_harness::text::{self, now_ns};
use bennu_harness::verdict::{Code, Kind, Verdict};

use crate::artifacts;
use crate::capture::{self, Seen};
use crate::crashpoint::CrashPoint;
use crate::fence::{Case as Fence, Frozen};
use crate::poc::{CrashMode, Mode, OraclePlant, Tracking, Variant as Pc};
use crate::qmp;
use crate::rig::{Result, Rig, write_new};
use crate::schedule::{self, Action};
use crate::topology::{
    self as topo, CLIENT, CLIENT_IP, GUEST_IP, GUEST_MAC, OTHER_GUEST_IP, OTHER_GUEST_MAC, PRIMARY,
    STANDBY,
};
use crate::trigger;

pub const NAMES: [&str; 129] = [
    "gate-kernel",
    "gate",
    "gate-early-release",
    "links",
    "move",
    "capture",
    "unprotected",
    "unprotected-noop-kill",
    "migration",
    "migration-no-announce",
    "migration-source-resumed",
    "hold",
    "guest",
    "poc",
    "poc-early-release",
    "poc-a2",
    "poc-a2-early-release",
    "poc-a2-kill-mid-ship",
    "poc-a2-oracle",
    "poc-a2-drop-page",
    "poc-c",
    "poc-c-early-release",
    "poc-c-ack-before-publication",
    "poc-c-unchecked",
    "poc-c-oracle",
    "poc-c-live-seed-oracle",
    "poc-c-live-seed-skip-pass",
    "poc-c-reseed-oracle",
    "poc-c-reseed-skip-pass",
    "poc-c-reseed-no-restart",
    "poc-c-clear-dirty-bit",
    "poc-c-fail-after-clear",
    "poc-c-migrate-refused",
    "poc-c-reboot",
    "poc-c-reboot-protected",
    "poc-c-reship-rom-byte",
    "poc-c-dev-field",
    "poc-c-drop-vq",
    "poc-c-late-hold",
    "poc-detect",
    "fence-promote-without-grant",
    "poc-c-production",
    "poc-taildrop",
    "poc-taildrop-unbounded",
    "poc-c-drop-rom-byte",
    "poc-c-dev-delta-base",
    "poch-oracle",
    "poch-xor-base",
    "poch-production",
    "poci-pitr",
    "poci-pitr-wrong-squash",
    "poc-d-periodic",
    "poc-d-sense",
    "poc-d-idle",
    "poc-d-output",
    "poc-d-output-blind-trigger",
    "poc-d-output-bg-quiet",
    "poc-d-output-plug",
    "poc-e-queue-passthrough",
    "poc-e-release-ahead",
    "crash-mid-cut",
    "crash-mid-transfer",
    "crash-after-commit",
    "crash-after-ack",
    "crash-mid-apply",
    "crash-mid-apply-no-redo",
    "crash-unreached",
    "crash-ack-before-commit",
    "crash-mid-preship",
    "crash-mid-preship-apply-early",
    "fence-partition",
    "fence-grant-before-fence",
    "fence-delayed-ack",
    "fence-delayed-ack-no-fence",
    "fence-standby-killed",
    "fence-standby-killed-unprotected",
    "fence-receiver-killed",
    "fence-receiver-killed-exit",
    "reprotect-cycles",
    "reprotect-receiver-killed",
    "reprotect-same-epoch",
    "reprotect-stale-hello",
    "reprotect-witness-return",
    "failover-cycles",
    "failover-cycles-5",
    "failover-cycles-supervisor",
    "failover-restart-now",
    "failover-restart-now-fresh-boot",
    "node-log-full",
    "node-log-full-complete",
    "witness-silent-client",
    "node-tunnel",
    "forge-heartbeat",
    "forge-claim",
    "forge-ack",
    "seed-pass-hold",
    "witness-flap-heals",
    "failover-cycles-ignore-lease",
    "fence-witness-unreachable",
    "fence-freeze-qemu",
    "fence-freeze-supervisor",
    "fence-isolate",
    "partition-primary-killed",
    "partition-qemu-dies",
    "pocj-qemu-dies",
    "partition-qemu-dies-rto5",
    "partition-false-qemu-gone",
    "partition-client-cut",
    "partition-client-cut-standby-down",
    "partition-witness-killed",
    "partition-primary-witness-cut",
    "partition-old-primary-returns",
    "partition-old-primary-returns-open-without-grant",
    "partition-old-primary-returns-late-ack",
    "partition-old-primary-returns-late-ack-any",
    "partition-repl-cut",
    "fence-self-check",
    "fence-self-check-never",
    "fence-isolate-rto5",
    "pocj-isolate",
    "pocj-isolate-rto5",
    "pocj-refused-isolate",
    "pocj-early-reemit",
    "rejoin-falsify",
    "rejoin-delta",
    "rejoin-full",
    "rejoin-delta-failover",
    "pocg-inflight",
    "pocg-release-next",
];

/// PoC-C with the page compare as a cross-check on every cut.
const C_CHECKED: Pc = Pc::C { cross_check: true };

pub fn run(name: &str, out: &Path, seed: u64) -> Result<()> {
    match name {
        "links" => links(out),
        "move" => moved_endpoint(out),
        "capture" => capture_attribution(out),
        "unprotected" => unprotected(out, seed, name, Kill::Real),
        "unprotected-noop-kill" => unprotected(out, seed, name, Kill::Noop),
        "migration" => migration(out, seed, name, Variant::Stock),
        "migration-no-announce" => migration(out, seed, name, Variant::NoAnnounce),
        "migration-source-resumed" => migration(out, seed, name, Variant::SourceResumed),
        "hold" => hold(out),
        "guest" => guest(out),
        "poc" => crate::poc::run(out, seed, name, Mode::Clean, Pc::A),
        "poc-early-release" => crate::poc::run(out, seed, name, Mode::EarlyRelease, Pc::A),
        "poc-a2" => crate::poc::run(out, seed, name, Mode::Clean, Pc::A2),
        "poc-a2-early-release" => crate::poc::run(out, seed, name, Mode::EarlyRelease, Pc::A2),
        "poc-a2-kill-mid-ship" => crate::poc::run(out, seed, name, Mode::KillMidShip, Pc::A2),
        "poc-a2-oracle" => crate::poc::oracle(out, name, Pc::A2, OraclePlant::None, None),
        "poc-a2-drop-page" => crate::poc::oracle(out, name, Pc::A2, OraclePlant::Page, None),
        "poc-c" => crate::poc::run(out, seed, name, Mode::Clean, C_CHECKED),
        "poc-c-early-release" => crate::poc::run(out, seed, name, Mode::EarlyRelease, C_CHECKED),
        "poc-c-ack-before-publication" => {
            crate::poc::run(out, seed, name, Mode::AckBeforePublication, C_CHECKED)
        }
        "poc-c-unchecked" => {
            crate::poc::run(out, seed, name, Mode::Clean, Pc::C { cross_check: false })
        }
        "poc-c-oracle" => crate::poc::oracle(out, name, C_CHECKED, OraclePlant::None, None),
        "poc-c-live-seed-oracle" => crate::poc::live_seed_oracle(out, name, false),
        "poc-c-live-seed-skip-pass" => crate::poc::live_seed_oracle(out, name, true),
        "poc-c-reseed-oracle" | "poc-c-reseed-skip-pass" | "poc-c-reseed-no-restart" => {
            crate::poc::reseed_oracle(out, name)
        }
        "poc-c-clear-dirty-bit" => {
            crate::poc::oracle(out, name, C_CHECKED, OraclePlant::Page, None)
        }
        "poc-c-fail-after-clear" => crate::poc::tracking(out, name, Tracking::FailAfterClear),
        "poc-c-migrate-refused" => crate::poc::tracking(out, name, Tracking::MigrateRefused),
        "poc-c-reboot" => crate::poc::run(out, seed, name, Mode::Reboot, C_CHECKED),
        "poc-c-reboot-protected" => crate::poc::run(
            out,
            seed,
            name,
            Mode::RebootProtected { plant_rom: false },
            C_CHECKED,
        ),
        "poc-c-reship-rom-byte" => crate::poc::run(
            out,
            seed,
            name,
            Mode::RebootProtected { plant_rom: true },
            C_CHECKED,
        ),
        "poc-c-dev-field" => crate::poc::run(out, seed, name, Mode::DevField, C_CHECKED),
        "poc-c-drop-vq" => crate::poc::run(out, seed, name, Mode::DropVq, C_CHECKED),
        "poc-c-late-hold" => crate::poc::late_hold(out, seed, name),
        "poc-detect" => crate::poc::run(out, seed, name, Mode::Detect, C_CHECKED),
        "poc-c-drop-rom-byte" => {
            crate::poc::oracle(out, name, C_CHECKED, OraclePlant::RomByte, None)
        }
        "poc-c-dev-delta-base" => {
            crate::poc::wrong_base(out, name, C_CHECKED, crate::poc::WrongBase::DevState)
        }
        "poch-oracle" => crate::poc::oracle(out, name, C_CHECKED, OraclePlant::None, Some("xlz4")),
        "poch-xor-base" => {
            crate::poc::wrong_base(out, name, C_CHECKED, crate::poc::WrongBase::XorPage)
        }
        "poch-production" => crate::poc::poch_production(out, seed, name),
        "poci-pitr" => crate::poci::pitr(out, name, false),
        "poci-pitr-wrong-squash" => crate::poci::pitr(out, name, true),
        "pocg-inflight" | "pocg-release-next" => crate::poc::pocg(out, seed, name),
        "poc-d-periodic" => crate::poc::run(
            out,
            seed,
            name,
            Mode::Clean,
            Pc::D {
                policy: "periodic",
                plug: false,
            },
        ),
        "poc-d-sense" => crate::poc::run(
            out,
            seed,
            name,
            Mode::Clean,
            Pc::D {
                policy: "sense",
                plug: false,
            },
        ),
        "poc-d-idle" => crate::poc::run(
            out,
            seed,
            name,
            Mode::Clean,
            Pc::D {
                policy: "idle",
                plug: false,
            },
        ),
        "poc-d-output" => crate::poc::run(
            out,
            seed,
            name,
            Mode::Clean,
            Pc::D {
                policy: "output",
                plug: false,
            },
        ),
        "poc-d-output-plug" => crate::poc::run(
            out,
            seed,
            name,
            Mode::Clean,
            Pc::D {
                policy: "output",
                plug: true,
            },
        ),
        "poc-d-output-bg-quiet" => crate::poc::run(
            out,
            seed,
            name,
            Mode::BackgroundQuiet,
            Pc::D {
                policy: "output-bg",
                plug: false,
            },
        ),
        "poc-e-queue-passthrough" => crate::poc::queue_passthrough(out, seed, name),
        "poc-e-release-ahead" => crate::poc::run(out, seed, name, Mode::ReleaseAhead, C_CHECKED),
        "poc-d-output-blind-trigger" => crate::poc::run(
            out,
            seed,
            name,
            Mode::BlindTrigger,
            Pc::D {
                policy: "output",
                plug: false,
            },
        ),
        "crash-mid-preship-apply-early" => crate::poc::crash_point(
            out,
            seed,
            name,
            CrashPoint::MidPreship,
            CrashMode::PreshipApplyEarly,
        ),
        "crash-mid-apply-no-redo" => {
            crate::poc::crash_point(out, seed, name, CrashPoint::MidApply, CrashMode::NoRedo)
        }
        "crash-unreached" => crate::poc::crash_point(
            out,
            seed,
            name,
            CrashPoint::AfterCommit,
            CrashMode::Unreached,
        ),
        n if n.starts_with("crash-") => {
            let p = CrashPoint::parse(&n["crash-".len()..])?;
            crate::poc::crash_point(out, seed, n, p, CrashMode::Clean)
        }
        "poc-c-production" => crate::poc::production(out, seed, name),
        "poc-taildrop" | "poc-taildrop-unbounded" => crate::poc::taildrop(out, seed, name),
        "fence-partition" => crate::fence::run(out, seed, name, Fence::Partition),
        "fence-grant-before-fence" => crate::fence::run(out, seed, name, Fence::GrantBeforeFence),
        "fence-promote-without-grant" => {
            crate::fence::run(out, seed, name, Fence::PromoteBeforeGrant)
        }
        "fence-delayed-ack" => {
            crate::fence::run(out, seed, name, Fence::DelayedAck { fence: true })
        }
        "fence-delayed-ack-no-fence" => {
            crate::fence::run(out, seed, name, Fence::DelayedAck { fence: false })
        }
        "fence-standby-killed" => {
            crate::fence::run(out, seed, name, Fence::StandbyKilled { unprotected: false })
        }
        "fence-standby-killed-unprotected" => {
            crate::fence::run(out, seed, name, Fence::StandbyKilled { unprotected: true })
        }
        "failover-cycles"
        | "failover-cycles-5"
        | "failover-cycles-ignore-lease"
        | "failover-cycles-supervisor" => crate::cycles::run(out, seed, name),
        "failover-restart-now" | "failover-restart-now-fresh-boot" => {
            crate::cycles::run_restart_now(out, seed, name)
        }
        "node-log-full" | "node-log-full-complete" | "witness-silent-client" | "node-tunnel" => {
            crate::nodefault::run(out, seed, name)
        }
        "forge-heartbeat" | "forge-claim" | "forge-ack" => crate::forge::run(out, name),
        "seed-pass-hold" => crate::poc::seed_pass_hold(out, seed),
        "witness-flap-heals" => crate::poc::witness_flap_heals(out, seed),
        "partition-old-primary-returns-late-ack" => {
            crate::fence::run(out, seed, name, Fence::ReturnsLateAck { any: false })
        }
        "partition-old-primary-returns-late-ack-any" => {
            crate::fence::run(out, seed, name, Fence::ReturnsLateAck { any: true })
        }
        "fence-receiver-killed" => {
            crate::fence::run(out, seed, name, Fence::ReceiverKilled { exit: false })
        }
        "fence-receiver-killed-exit" => {
            crate::fence::run(out, seed, name, Fence::ReceiverKilled { exit: true })
        }
        "reprotect-cycles"
        | "reprotect-stale-hello"
        | "reprotect-same-epoch"
        | "reprotect-witness-return"
        | "reprotect-receiver-killed" => {
            let stale_hello = name == "reprotect-stale-hello";
            let same_epoch = name == "reprotect-same-epoch";
            let witness_return = name == "reprotect-witness-return";
            // TASK-0157: a receiver killed mid-run, then the returning
            // standby's receiver killed in its live seed.
            let receiver = name == "reprotect-receiver-killed";
            let opts = crate::fence::Opts {
                reprotect: Some(crate::reprotect::Reprotect {
                    cycles: if stale_hello || witness_return || same_epoch {
                        1
                    } else if receiver {
                        2
                    } else {
                        3
                    },
                    stale_hello,
                    same_epoch,
                    witness_return,
                    receiver,
                }),
                live_seed: receiver.then_some(2),
                case: Some("reprotect-cycles"),
                ..crate::fence::Opts::default()
            };
            crate::fence::run_with(out, seed, name, Fence::PrimaryKilled, opts)
        }
        "fence-witness-unreachable" => {
            crate::fence::run(out, seed, name, Fence::WitnessUnreachable)
        }
        "fence-freeze-qemu" => crate::fence::run(out, seed, name, Fence::Freeze(Frozen::Qemu)),
        "partition-primary-killed" => crate::fence::run(out, seed, name, Fence::PrimaryKilled),
        "partition-qemu-dies" => crate::fence::run(out, seed, name, Fence::QemuDies),
        // Without the journal the client's request sent after QEMU died
        // is lost at the dead tap and the next reply waits out the
        // client's retransmit timer; these two take that timer away, by
        // the journal's injection or by the control's rto_min.
        "pocj-qemu-dies" | "partition-qemu-dies-rto5" => {
            let opts = crate::fence::Opts {
                journal: if name == "pocj-qemu-dies" {
                    crate::fence::Journal::On
                } else {
                    crate::fence::Journal::Off
                },
                client_rto_min_ms: name
                    .ends_with("-rto5")
                    .then_some(crate::fence::RTO_MIN_CONTROL_MS),
                case: Some("partition-qemu-dies"),
                ..crate::fence::Opts::default()
            };
            crate::fence::run_with(out, seed, name, Fence::QemuDies, opts)
        }
        "partition-false-qemu-gone" => crate::fence::run(out, seed, name, Fence::FalseQemuGone),
        "partition-client-cut" => crate::fence::run(out, seed, name, Fence::ClientCut),
        "partition-client-cut-standby-down" => {
            crate::fence::run(out, seed, name, Fence::StandbyUplinkDown)
        }
        "partition-witness-killed" => crate::fence::run(out, seed, name, Fence::WitnessKilled),
        "partition-primary-witness-cut" => {
            crate::fence::run(out, seed, name, Fence::PrimaryWitnessCut)
        }
        "partition-old-primary-returns" => {
            crate::fence::run(out, seed, name, Fence::OldPrimaryReturns { open: false })
        }
        "partition-old-primary-returns-open-without-grant" => {
            crate::fence::run(out, seed, name, Fence::OldPrimaryReturns { open: true })
        }
        "partition-repl-cut" => crate::fence::run(out, seed, name, Fence::ReplCut),
        "fence-self-check" => crate::fence::run(out, seed, name, Fence::SelfCheck { never: false }),
        "fence-self-check-never" => {
            crate::fence::run(out, seed, name, Fence::SelfCheck { never: true })
        }
        n if n.starts_with("weather-") => {
            let (w, kill, plant) = crate::weather::parse_scenario(n)?;
            let case = if kill && w == "data-down" {
                Fence::StaleKilled {
                    adopt: plant == Some(crate::weather::Plant::AdoptTerm),
                }
            } else if kill {
                Fence::PrimaryKilled
            } else {
                Fence::Weather {
                    failover: crate::weather::case(w, 0)?.expect
                        == crate::weather::Expect::Failover,
                }
            };
            crate::fence::run(out, seed, n, case)
        }
        "fence-freeze-supervisor" => {
            crate::fence::run(out, seed, name, Fence::Freeze(Frozen::Supervisor))
        }
        n if n.starts_with("rejoin-") => {
            let (base, knobs) = crate::rejoin::parse(n)?;
            crate::fence::run_with(
                out,
                seed,
                name,
                Fence::Isolate,
                crate::fence::Opts {
                    journal: crate::fence::Journal::On,
                    case: Some("pocj-isolate"),
                    knobs,
                    rejoin: Some(match base {
                        "rejoin-falsify" => crate::rejoin::Mode::Falsify,
                        b => crate::rejoin::Mode::Rejoin {
                            delta: b != "rejoin-full",
                            failover: b.ends_with("-failover"),
                            compare: knobs == crate::qemu::Knobs::default(),
                        },
                    }),
                    ..Default::default()
                },
            )
        }
        n if n.starts_with("pocj-") || n.starts_with("fence-isolate") => {
            let opts = crate::fence::parse_pocj(n)?;
            crate::fence::run_with(out, seed, n, Fence::Isolate, opts)
        }
        n if n.starts_with("eval-") => crate::poc::eval(out, seed, n),
        n if n.starts_with("scale-oracle-") => crate::poc::scale_oracle(out, n),
        n if n.starts_with("poc-c-live-seed-oracle-m") => {
            crate::poc::live_seed_oracle(out, n, false)
        }
        n if n.starts_with("profile-") => crate::profile::run(out, n),
        n if n.starts_with("bench-") => crate::bench::run(out, n),
        n if n.starts_with("measure-") => crate::poc::measure(out, seed, n),
        n if n.starts_with("silence-") => crate::poc::silence(out, seed, n),
        "gate-kernel" => crate::gate_scenarios::kernel(out),
        "gate" => crate::gate_scenarios::run(out, name, false),
        "gate-early-release" => crate::gate_scenarios::run(out, name, true),
        _ => Err(format!(
            "unknown scenario '{name}' (known: {})",
            NAMES.join(", ")
        )),
    }
}

pub(crate) fn say(msg: &str) {
    eprintln!("bennu-rig: {msg}");
}

pub(crate) fn ensure(cond: bool, msg: impl FnOnce() -> String) -> Result<()> {
    if cond { Ok(()) } else { Err(msg()) }
}

/// Probe timeout. Generous for a veth hop; an unreachable path costs this
/// much per matrix row.
const PROBE_MS: u64 = 1000;

fn finish(child: Child) -> Result<bool> {
    let out = child
        .wait_with_output()
        .map_err(|e| format!("probe wait: {e}"))?;
    Ok(out.status.success())
}

/// Probe every path at once; reachability per path.
fn probe_all(rig: &mut Rig, paths: &[topo::Path]) -> Result<Vec<bool>> {
    let children = paths
        .iter()
        .map(|p| rig.start_probe(p, PROBE_MS))
        .collect::<Result<Vec<_>>>()?;
    children.into_iter().map(finish).collect()
}

/// Probe until reachability equals `want`. A path that answers although it
/// should not fails at once; one that does not answer yet is retried (ARP
/// and carrier take a moment after a restore).
fn expect_matrix(rig: &mut Rig, paths: &[topo::Path], want: &[bool], ctx: &str) -> Result<()> {
    const ATTEMPTS: usize = 3;
    for attempt in 1..=ATTEMPTS {
        let got = probe_all(rig, paths)?;
        if got == want {
            return Ok(());
        }
        let leaks: Vec<String> = paths
            .iter()
            .zip(want.iter().zip(&got))
            .filter(|(_, (w, g))| !**w && **g)
            .map(|(p, _)| p.label())
            .collect();
        if !leaks.is_empty() || attempt == ATTEMPTS {
            let rows: Vec<String> = paths
                .iter()
                .zip(want.iter().zip(&got))
                .map(|(p, (w, g))| format!("  {}: want {w}, got {g}", p.label()))
                .collect();
            return Err(format!("{ctx}: traffic differs:\n{}", rows.join("\n")));
        }
    }
    unreachable!()
}

/// Minimum RTT of three pings, ms.
fn ping_min_ms(rig: &mut Rig, from: &str, to: Ipv4Addr) -> Result<f64> {
    let out = rig.run(
        from,
        &["ping", "-n", "-q", "-c", "3", "-i", "0.05", &to.to_string()],
    )?;
    // "rtt min/avg/max/mdev = 0.031/0.040/0.051/0.008 ms"
    out.lines()
        .find_map(|l| l.split_once(" = ").filter(|(k, _)| k.starts_with("rtt")))
        .and_then(|(_, v)| v.split('/').next())
        .and_then(|m| m.parse().ok())
        .ok_or_else(|| format!("no rtt in ping output: {out}"))
}

/// AC: cutting one link leaves the others working, by traffic.
fn links(out: &Path) -> Result<()> {
    let mut rig = Rig::build(out)?;
    rig.place_guest(PRIMARY, GUEST_IP, GUEST_MAC, false)?;
    rig.place_guest(STANDBY, OTHER_GUEST_IP, OTHER_GUEST_MAC, false)?;
    rig.announce(PRIMARY)?;
    rig.announce(STANDBY)?;
    let paths = topo::paths();
    let all = vec![true; paths.len()];
    expect_matrix(&mut rig, &paths, &all, "intact rig")?;
    say("links: every path answers on the intact rig");
    for l in topo::links() {
        rig.cut(&l.name)?;
        let want = topo::expected(&paths, &l.name);
        expect_matrix(&mut rig, &paths, &want, &format!("{} cut", l.name))?;
        rig.restore(&l.name)?;
        expect_matrix(&mut rig, &paths, &all, &format!("{} restored", l.name))?;
        let broken = want.iter().filter(|w| !**w).count();
        say(&format!(
            "links: cut {}: {broken} path(s) down, {} up; restored",
            l.name,
            want.len() - broken
        ));
    }
    // netem on both veth ends: a one-way delay d shows up twice in the RTT.
    let to = topo::addr(STANDBY, topo::Segment::Repl).expect("standby repl address");
    const DELAY_US: u64 = 20_000;
    let base = ping_min_ms(&mut rig, PRIMARY, to)?;
    rig.netem("primary-repl", DELAY_US)?;
    let shaped = ping_min_ms(&mut rig, PRIMARY, to)?;
    rig.netem("primary-repl", 0)?;
    let after = ping_min_ms(&mut rig, PRIMARY, to)?;
    let two_way = 2.0 * DELAY_US as f64 / 1000.0;
    ensure(shaped >= two_way && shaped < two_way + 20.0, || {
        format!(
            "netem {DELAY_US}us on primary-repl: rtt {shaped} ms, want >= {two_way} ms (both ends)"
        )
    })?;
    ensure(base < 5.0 && after < 5.0, || {
        format!("unshaped rtt {base} ms before, {after} ms after netem")
    })?;
    say(&format!(
        "links: netem {DELAY_US}us both ends: rtt {base:.2} -> {shaped:.2} -> {after:.2} ms"
    ));
    // Each capture point saw the traffic of its own link.
    let seen = rig.stop_captures()?;
    for l in topo::links() {
        ensure(seen.iter().any(|s| s.link == l.name), || {
            format!("capture on {} recorded nothing", l.name)
        })?;
    }
    Ok(())
}

fn client_neighbour_mac(rig: &mut Rig, ip: Ipv4Addr) -> Result<String> {
    let s = rig.run(CLIENT, &["ip", "neigh", "show", &ip.to_string()])?;
    // "10.0.0.100 dev up lladdr 52:54:00:00:00:64 REACHABLE"
    s.split_whitespace()
        .skip_while(|w| *w != "lladdr")
        .nth(1)
        .map(str::to_string)
        .ok_or_else(|| format!("client has no neighbour entry for {ip}: '{}'", s.trim()))
}

fn guest_path() -> topo::Path {
    topo::paths()
        .into_iter()
        .find(|p| p.probe == topo::Probe::Guest && p.to == GUEST_IP)
        .expect("topology has a client -> guest path")
}

fn probe_once(rig: &mut Rig, timeout_ms: u64) -> Result<bool> {
    let c = rig.start_probe(&guest_path(), timeout_ms)?;
    finish(c)
}

/// AC: an endpoint moved from the primary to the standby namespace stays
/// reachable at the same IP and MAC. The primary's uplink stays up, so the
/// switch keeps the guest's MAC on that port until the guest announces
/// itself: shown by a probe that fails before the announce.
fn moved_endpoint(out: &Path) -> Result<()> {
    let mut rig = Rig::build(out)?;
    rig.place_guest(PRIMARY, GUEST_IP, GUEST_MAC, false)?;
    rig.announce(PRIMARY)?;
    ensure(probe_once(&mut rig, PROBE_MS)?, || {
        "guest on primary not reachable".into()
    })?;
    let mac = topo::fmt_mac(GUEST_MAC);
    let before = client_neighbour_mac(&mut rig, GUEST_IP)?;
    ensure(before == mac, || {
        format!("client resolves {GUEST_IP} to {before}, not {mac}")
    })?;
    let moved_t = rig.remove_guest(PRIMARY)?;
    rig.place_guest(STANDBY, GUEST_IP, GUEST_MAC, false)?;
    ensure(!probe_once(&mut rig, 1500)?, || {
        "moved guest answered before announcing itself: the switch flooded or relearned \
         without an announce, so this run cannot show the announce matters"
            .into()
    })?;
    say(
        "move: without an announce the moved guest is unreachable (switch still points at primary-up)",
    );
    rig.announce(STANDBY)?;
    ensure(probe_once(&mut rig, PROBE_MS)?, || {
        "moved guest not reachable after its announce".into()
    })?;
    let after = client_neighbour_mac(&mut rig, GUEST_IP)?;
    ensure(after == mac, || {
        format!("after the move the client resolves {GUEST_IP} to {after}, not {mac}")
    })?;
    say(&format!(
        "move: after the announce {GUEST_IP} ({mac}) answers from the standby"
    ));
    let seen = rig.stop_captures()?;
    let from = |node: &str, after: bool| {
        seen.iter()
            .filter(|s| {
                s.headers.src_mac == GUEST_MAC && s.node == node && (s.t >= moved_t) == after
            })
            .count()
    };
    ensure(from(PRIMARY, false) > 0 && from(STANDBY, true) > 0, || {
        format!(
            "captures: guest frames from primary before the move {}, from standby after {}",
            from(PRIMARY, false),
            from(STANDBY, true)
        )
    })?;
    ensure(
        from(PRIMARY, true) == 0 && from(STANDBY, false) == 0,
        || {
            format!(
                "captures: guest frames from primary after the move {}, from standby before {}",
                from(PRIMARY, true),
                from(STANDBY, false)
            )
        },
    )?;
    say("move: captures put the guest on primary-up before the move, standby-up after");
    Ok(())
}

/// The node a chatter datagram names, if the frame is one.
fn chatter_tag(s: &Seen) -> Option<String> {
    let p = s.headers.udp_payload.as_ref()?;
    let text = std::str::from_utf8(p).ok()?;
    text.split(' ').next().map(str::to_string)
}

/// Every chatter frame was captured on a link of the node it names.
fn check_tags(seen: &[Seen]) -> Result<usize> {
    let mut n = 0;
    for s in seen.iter().filter(|s| s.headers.src_mac == GUEST_MAC) {
        if let Some(tag) = chatter_tag(s) {
            n += 1;
            ensure(tag == s.node, || {
                format!(
                    "frame from guest on {tag} attributed to {} ({})",
                    s.node, s.link
                )
            })?;
        }
    }
    Ok(n)
}

const CHATTER_RUN: Duration = Duration::from_millis(300);

/// AC: switch capture attributes packets to nodes; a planted two-emitter
/// run is flagged and an honest handover is not.
fn capture_attribution(out: &Path) -> Result<()> {
    let mut rig = Rig::build(out)?;
    // Honest handover: primary emits, its uplink is cut for a while (the
    // capture must still see it: it sits in front of the cut), then the
    // primary is killed and the standby takes over.
    rig.place_guest(PRIMARY, GUEST_IP, GUEST_MAC, true)?;
    rig.announce(PRIMARY)?;
    thread::sleep(CHATTER_RUN);
    // A probe in each phase: its TCP replies show the switch -> node
    // direction, the client's ICMP answers to chatter the other one.
    ensure(probe_once(&mut rig, PROBE_MS)?, || {
        "guest on primary not reachable".into()
    })?;
    let cut_t = rig.cut("primary-up")?;
    thread::sleep(CUT_GRACE);
    let through = probe_once(&mut rig, CHATTER_RUN.as_millis() as u64)?;
    ensure(!through, || "guest answered through a cut uplink".into())?;
    // `rig.restore` stamps link-up before the link carries traffic again,
    // so the cut window ends at that stamp.
    let restore_t = rig.restore("primary-up")?;
    let kill_t = rig.kill_node(PRIMARY, None)?;
    rig.place_guest(STANDBY, GUEST_IP, GUEST_MAC, true)?;
    rig.announce(STANDBY)?;
    thread::sleep(CHATTER_RUN);
    rig.remove_guest(STANDBY)?;
    for l in topo::links_of(PRIMARY) {
        rig.restore(&l)?;
    }
    // Planted bug: both nodes emit the guest's frames at once.
    let planted_t = now_ns();
    rig.place_guest(PRIMARY, GUEST_IP, GUEST_MAC, true)?;
    rig.place_guest(STANDBY, GUEST_IP, GUEST_MAC, true)?;
    thread::sleep(CHATTER_RUN);
    let seen = rig.stop_captures()?;

    let (honest, planted): (Vec<Seen>, Vec<Seen>) = seen.into_iter().partition(|s| s.t < planted_t);
    let tagged = check_tags(&honest)? + check_tags(&planted)?;
    say(&format!(
        "capture: {tagged} chatter frames, each on a link of the node that sent it"
    ));

    let during_cut = honest
        .iter()
        .filter(|s| s.headers.src_mac == GUEST_MAC && s.node == PRIMARY)
        .filter(|s| (cut_t..restore_t).contains(&s.t))
        .count();
    ensure(during_cut > 0, || {
        "no primary frames captured while primary-up was cut: the capture is behind the cut".into()
    })?;
    say(&format!(
        "capture: {during_cut} primary frames captured while its uplink was cut"
    ));
    cut_blocks_both_directions(&honest, cut_t, restore_t)?;

    let after_kill = capture::emitted_after(&honest, GUEST_MAC, PRIMARY, kill_t);
    let standby = capture::emitted_after(&honest, GUEST_MAC, STANDBY, 0);
    ensure(after_kill == 0 && standby > 0, || {
        format!("honest handover: primary emitted {after_kill} after the kill, standby {standby}")
    })?;
    if let Some(e) = capture::two_emitters(&honest, GUEST_MAC) {
        return Err(format!("honest handover flagged as two emitters: {e:?}"));
    }
    say("capture: honest handover: primary silent after its kill, not flagged");

    let e = capture::two_emitters(&planted, GUEST_MAC)
        .ok_or("planted two-emitter run was not flagged")?;
    let mut pair = [e.a.as_str(), e.b.as_str()];
    pair.sort();
    ensure(pair == [PRIMARY, STANDBY], || {
        format!("flagged the wrong nodes: {e:?}")
    })?;
    say(&format!(
        "capture: planted run flagged: {} emitted at {}, {} at {}, {} again at {}",
        e.a, e.a_t1, e.b, e.b_t, e.a, e.a_t2
    ));
    Ok(())
}

/// The `bennu-harness` binary built next to this one.
pub(crate) fn harness(rig: &Rig) -> Result<PathBuf> {
    let p = rig.exe().with_file_name("bennu-harness");
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!(
            "{} not found: build the workspace (cargo build --workspace) first",
            p.display()
        ))
    }
}

pub(crate) fn fresh_nonce(harness: &Path) -> Result<u64> {
    let out = Command::new(harness)
        .arg("nonce")
        .output()
        .map_err(|e| format!("bennu-harness nonce: {e}"))?;
    if !out.status.success() {
        return Err(format!("bennu-harness nonce: {}", out.status));
    }
    text::parse_nonce(String::from_utf8_lossy(&out.stdout).trim())
}

/// Client settings of the journey. The reply timeout bounds the run after
/// the kill; the interval is small so failover latency carries little idle
/// time (acceptance/FORMATS.md, verdict).
const REPLY_TIMEOUT_MS: u64 = 1500;
/// Reply timeout of the positive control (the client's default). The rig
/// stands in for a failover manager there; on a heavily loaded host its
/// own steps (QMP, tc, SIGKILL) took up to 2.5 s from ack K to the kill,
/// and a lost transaction is retried at TCP backoff steps (0.2, 0.6, 1.4,
/// 3.0, 6.2 s), so 1.5 s would fail the PASS path for the rig's slowness.
/// The failover latency is recorded either way.
pub(crate) const POSITIVE_REPLY_TIMEOUT_MS: u64 = 10_000;
const CLIENT_INTERVAL_MS: u64 = 10;
/// Bounds a client that never reaches the kill ack (a hung guest).
const KILL_TRIGGER_TIMEOUT: Duration = Duration::from_secs(30);

/// How the journey kills the primary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kill {
    /// `Rig::kill_node`: cut every link, SIGKILL QEMU, reap it.
    Real,
    /// Planted rig bug: the rig logs the cuts, the kill and the death, and
    /// does none of them. The run must come out INVALID.
    Noop,
}

/// What a journey run must give: `acceptance/journey.expected`, compiled
/// in so the rig cannot run against a different expectation.
pub(crate) const JOURNEY_EXPECTED: &str = include_str!("../../../acceptance/journey.expected");

/// One line of `acceptance/journey.expected`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct JourneyCase {
    scenario: String,
    kind: Kind,
    /// The verdict's reason codes, in the checker's order.
    codes: Vec<Code>,
}

pub(crate) fn journey_case(text: &str, scenario: &str) -> Result<JourneyCase> {
    let mut found = Vec::new();
    for l in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let bad = |why: &str| format!("acceptance/journey.expected: {why}: '{l}'");
        let mut w = l.split(' ');
        let (Some(s), Some(v)) = (w.next(), w.next()) else {
            return Err(bad("want <scenario> <verdict> <reason code>..."));
        };
        let kind = [Kind::Pass, Kind::Fail, Kind::Invalid]
            .into_iter()
            .find(|k| k.as_str() == v)
            .ok_or_else(|| bad("unknown verdict"))?;
        let codes = w
            .map(|c| Code::parse(c).ok_or_else(|| bad(&format!("unknown reason code '{c}'"))))
            .collect::<Result<Vec<Code>>>()?;
        // The checker derives the verdict from the reasons; so does this file.
        let derived = codes.first().map_or(Kind::Pass, |c| c.kind());
        if derived != kind || codes.iter().any(|c| c.kind() != kind) {
            return Err(bad("the reason codes do not give this verdict"));
        }
        if s == scenario {
            found.push(JourneyCase {
                scenario: s.to_string(),
                kind,
                codes,
            });
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        n => Err(format!(
            "acceptance/journey.expected: {n} lines for '{scenario}', want 1"
        )),
    }
}

/// Why the checker's output (`verdict` text, exit code) is not what `want`
/// says, or `None` if it is: a well-formed verdict of that kind, every
/// reason code in order, and the exit code that goes with the kind.
fn journey_mismatch(want: &JourneyCase, exit: Option<i32>, verdict: &str) -> Option<String> {
    let wanted = format!(
        "{} {} {:?} (exit {})",
        want.scenario,
        want.kind,
        want.codes.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        want.kind.exit_code()
    );
    let got = match Verdict::parse(verdict, "verdict") {
        Ok(v) => v,
        Err(e) => {
            return Some(format!(
                "{wanted}: verdict does not parse ({e}), exit {exit:?}"
            ));
        }
    };
    let codes: Vec<Code> = got.reasons().iter().map(|r| r.code).collect();
    let same =
        got.kind() == want.kind && codes == want.codes && exit == Some(want.kind.exit_code());
    (!same).then(|| {
        format!(
            "want {wanted}, got {} {:?} (exit {exit:?})",
            got.kind(),
            codes.iter().map(|c| c.as_str()).collect::<Vec<_>>()
        )
    })
}

/// `git describe --always --dirty` of the repo this rig was built from.
fn bennu_commit() -> Result<String> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["describe", "--always", "--dirty", "--abbrev=12"])
        .output()
        .map_err(|e| format!("git describe in {}: {e}", repo.display()))?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || s.is_empty() {
        return Err(format!(
            "git describe in {} failed ({}): {}",
            repo.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(s)
}

/// Planted rig bug for [`Kill::Noop`]: the rig log says `node`'s links went
/// down and it was killed and died, but nothing was done. Mirrors the
/// events of `Rig::kill_node`; if that gains an event, so must this, or
/// the plant becomes a weaker lie than intended.
fn noop_kill(rig: &mut Rig, node: &str, after_ack: u64) -> Result<u64> {
    for link in topo::links_of(node) {
        rig.event(|t| RigEvent::LinkDown {
            t,
            link,
            after_ack: None,
        })?;
    }
    let kill_t = rig.event(|t| RigEvent::Kill {
        t,
        node: node.to_string(),
        after_ack: Some(after_ack),
    })?;
    rig.event(|t| RigEvent::Dead {
        t,
        node: node.to_string(),
    })?;
    Ok(kill_t)
}

/// Where a journey's client pauses its workload until the rig releases
/// it (`--hold-after-ack`), relative to the kill ack K.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldAt {
    None,
    /// After ack K: the guest is quiet at the kill.
    KillAck,
    /// After ack K-1: the rig acts before transaction K is sent.
    BeforeKillAck,
    /// After this ack: the rig acts before the next transaction is sent.
    At(u64),
}

impl HoldAt {
    pub(crate) fn ack(self, sched: &schedule::Schedule) -> Option<u64> {
        match self {
            HoldAt::None => None,
            HoldAt::KillAck => Some(sched.kill_after_ack),
            HoldAt::BeforeKillAck => Some(sched.kill_after_ack - 1),
            HoldAt::At(k) => Some(k),
        }
    }
}

/// Write `schedule` and `params` of a journey run; the schedule of `seed`.
pub(crate) fn journey_setup(
    out: &Path,
    seed: u64,
    scenario: &str,
    reply_timeout_ms: u64,
    hold: HoldAt,
) -> Result<schedule::Schedule> {
    journey_setup_with(out, seed, scenario, reply_timeout_ms, hold, |_| ())
}

/// [`journey_setup`], with the seed's schedule adjusted before it is
/// written (measurement runs that need a longer window).
pub(crate) fn journey_setup_with(
    out: &Path,
    seed: u64,
    scenario: &str,
    reply_timeout_ms: u64,
    hold: HoldAt,
    adjust: impl FnOnce(&mut schedule::Schedule),
) -> Result<schedule::Schedule> {
    // Witness links may flap: losing one does not stop the client.
    let wit = topo::segment_links(topo::Segment::Wit);
    let mut sched = schedule::schedule(seed, &wit);
    adjust(&mut sched);
    write_new(&out.join("schedule"), &sched.render())?;
    let host_kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map_err(|e| format!("/proc/sys/kernel/osrelease: {e}"))?;
    let params = artifacts::Params {
        scenario,
        host_kernel: &host_kernel,
        bennu_commit: &bennu_commit()?,
        client_interval_ms: CLIENT_INTERVAL_MS,
        client_reply_timeout_ms: reply_timeout_ms,
        client_hold_after_ack: hold.ack(&sched),
    };
    write_new(&out.join("params"), &params.render())?;
    Ok(sched)
}

/// The manifest of a journey with `standbys`, written to the run
/// directory. Only the primary's links are listed: those are the links
/// the kill takes down.
pub(crate) fn journey_manifest(
    out: &Path,
    harness: &Path,
    sched: &schedule::Schedule,
    standbys: &[&str],
    crash_point: Option<&str>,
) -> Result<Manifest> {
    let manifest = Manifest {
        nonce: fresh_nonce(harness)?,
        min_acks_before_kill: sched.kill_after_ack,
        primary: PRIMARY.into(),
        standbys: standbys.iter().map(|s| s.to_string()).collect(),
        links: topo::links_of(PRIMARY)
            .into_iter()
            .map(|l| (l, PRIMARY.to_string()))
            .collect(),
        crash_point: crash_point.map(str::to_string),
        expect: None,
    };
    write_new(&out.join("manifest"), &manifest.render())?;
    Ok(manifest)
}

/// Start the journey's client in the client namespace, logging to
/// `client.log`.
pub(crate) fn spawn_journey_client(
    rig: &mut Rig,
    harness: &Path,
    out: &Path,
    manifest: &Manifest,
    sched: &schedule::Schedule,
    reply_timeout_ms: u64,
    hold: Option<(u64, &Path)>,
) -> Result<Child> {
    let exe = harness.to_string_lossy().into_owned();
    let server = format!("{GUEST_IP}:{}", topo::GUEST_PORT_TCP);
    let (nonce, count, bytes) = (
        text::fmt_nonce(manifest.nonce),
        sched.transactions.to_string(),
        sched.payload_bytes.to_string(),
    );
    let log = out.join("client.log").to_string_lossy().into_owned();
    let (interval, timeout) = (CLIENT_INTERVAL_MS.to_string(), reply_timeout_ms.to_string());
    let mut argv = vec![
        exe.as_str(),
        "client",
        "--server",
        &server,
        "--nonce",
        &nonce,
        "--count",
        &count,
        "--log",
        &log,
        "--interval-ms",
        &interval,
        "--payload-bytes",
        &bytes,
        "--reply-timeout-ms",
        &timeout,
    ];
    let held = hold.map(|(k, p)| (k.to_string(), p.to_string_lossy().into_owned()));
    if let Some((k, f)) = &held {
        argv.extend(["--hold-after-ack", k, "--hold-file", f]);
    }
    rig.spawn_logged(CLIENT, &argv, &out.join("client.stderr"))
}

/// Follow the client log, firing the schedule's faults on their acks,
/// until the K-th ack (the kill trigger). Returns that ack. A client
/// that ends first, or no K-th ack within [`KILL_TRIGGER_TIMEOUT`], is an
/// error (and the client is stopped).
pub(crate) fn wait_kill_ack(
    rig: &mut Rig,
    client: &mut Child,
    out: &Path,
    sched: &schedule::Schedule,
) -> Result<trigger::Ack> {
    let client_log = out.join("client.log");
    // Long eval runs (PoC-I's a<N>) get 200 ms per ack beyond the bound.
    let bound = KILL_TRIGGER_TIMEOUT.max(Duration::from_millis(200) * sched.kill_after_ack as u32);
    let deadline = Instant::now() + bound;
    let mut pending = sched.faults.iter().peekable();
    // Witness links this wait cut: each heals on its restore ack or after
    // [`schedule::FLAP_MAX`], whichever comes first.
    let mut flapped: Vec<&str> = Vec::new();
    loop {
        // The client creates its log once connected; until then, no acks.
        let text = match fs::read_to_string(&client_log) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", client_log.display())),
        };
        let p = trigger::scan(&text);
        let acks = p.acks.len() as u64;
        // Only faults up to this wait's ack: a caller that waits in stages
        // (an early ack, then K) keeps the later ones, which must not fire
        // twice when the client ran ahead of the poll.
        while let Some(f) = pending.next_if(|f| f.after_ack <= acks.min(sched.kill_after_ack)) {
            match &f.action {
                Action::Cut(l) => {
                    rig.cut(l)?;
                    flapped.push(l);
                }
                // Healed on time already.
                Action::Restore(l) if rig.cut_for(l).is_none() => {}
                Action::Restore(l) => rig.restore(l).map(drop)?,
            }
        }
        for l in &flapped {
            if rig.cut_for(l).is_some_and(|d| d >= schedule::FLAP_MAX) {
                rig.restore(l)?;
            }
        }
        if acks >= sched.kill_after_ack {
            return Ok(p.acks[sched.kill_after_ack as usize - 1]);
        }
        if let Some(end) = p.end {
            let _ = client.kill();
            return Err(format!(
                "client ended '{end}' after {acks} acks, before the kill at {}",
                sched.kill_after_ack
            ));
        }
        if Instant::now() > deadline {
            let _ = client.kill();
            return Err(format!("no kill trigger within {bound:?} ({acks} acks)"));
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// Judge the run directory with `bennu-harness check --run` (exactly as
/// `just replay` re-judges it), write `verdict`, and fail unless the
/// verdict is `want` and the directory holds every TESTING.md artifact
/// field (and, with `query`, the query result).
pub(crate) fn judge_journey(
    out: &Path,
    harness: &Path,
    want: &JourneyCase,
    query: bool,
) -> Result<()> {
    let scenario = &want.scenario;
    let checked = Command::new(harness)
        .arg("check")
        .arg("--run")
        .arg(out)
        .output()
        .map_err(|e| format!("bennu-harness check: {e}"))?;
    let verdict = String::from_utf8_lossy(&checked.stdout).into_owned();
    write_new(&out.join("verdict"), &verdict)?;
    // Both checks are reported together: an incomplete directory matters
    // most on a run whose verdict is wrong.
    let gaps = artifacts::gaps(
        |f| fs::read_to_string(out.join(f)).ok(),
        |f| out.join(f).is_file(),
        query,
    );
    let mismatch = journey_mismatch(want, checked.status.code(), &verdict);
    let mut problems: Vec<String> = mismatch.into_iter().collect();
    if !gaps.is_empty() {
        problems.push(format!(
            "run directory lacks TESTING.md artifact fields:\n  {}",
            gaps.join("\n  ")
        ));
    }
    if !problems.is_empty() {
        return Err(format!(
            "{scenario}: {}\n{verdict}{}",
            problems.join("\n"),
            String::from_utf8_lossy(&checked.stderr)
        ));
    }
    say(&format!(
        "{scenario}: checker says {} {:?}, as acceptance/journey.expected wants; artifacts complete",
        want.kind,
        want.codes.iter().map(|c| c.as_str()).collect::<Vec<_>>()
    ));
    Ok(())
}

/// The unprotected journey (negative control, TESTING.md "Prove the check
/// bites", Rig): the reference guest boots under KVM on the primary, with
/// no standby. Schedule from the seed, manifest, client; faults and then
/// the kill fire on the client's acks; captures, rig log, then the
/// acceptance checker. The verdict must be the one in
/// `acceptance/journey.expected` for `scenario`, and the run directory must
/// hold every field TESTING.md "Failure artifacts" lists.
fn unprotected(out: &Path, seed: u64, scenario: &str, kill: Kill) -> Result<()> {
    let want = journey_case(JOURNEY_EXPECTED, scenario)?;
    let sched = journey_setup(out, seed, scenario, REPLY_TIMEOUT_MS, HoldAt::None)?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let boot = rig.boot_vm(
        PRIMARY,
        GUEST_IP,
        GUEST_MAC,
        crate::qemu::Knobs::default(),
        None,
    )?;
    let manifest = journey_manifest(out, &harness, &sched, &[], None)?;
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "seed {seed}, {scenario}: guest booted on {PRIMARY} in {} ms, no standby",
            boot.as_millis()
        ),
    })?;
    if sched.repl_netem.delay_us > 0 {
        rig.netem("primary-repl", sched.repl_netem.delay_us)?;
    }
    let mut client = spawn_journey_client(
        &mut rig,
        &harness,
        out,
        &manifest,
        &sched,
        REPLY_TIMEOUT_MS,
        None,
    )?;
    let ack = wait_kill_ack(&mut rig, &mut client, out, &sched)?;
    let kill_t = match kill {
        Kill::Real => rig.kill_node(PRIMARY, Some(ack.seq))?,
        Kill::Noop => noop_kill(&mut rig, PRIMARY, ack.seq)?,
    };
    note_kill_latency(&mut rig, ack, kill_t)?;
    let status = client.wait().map_err(|e| format!("client wait: {e}"))?;
    say(&format!(
        "{scenario}: seed {seed}: killed ({kill:?}) after ack {} of {}; client {status}",
        sched.kill_after_ack, sched.transactions
    ));
    // No node was promoted, so there is no query to run.
    let seen = rig.stop_captures()?;
    single_emitter(&seen)?;
    rig.write_guest_frames(&seen, &[PRIMARY])?;
    if kill == Kill::Noop {
        // The planted kill left QEMU running; stop it now the evidence is in.
        rig.remove_guest(PRIMARY)?;
    }
    judge_journey(out, &harness, &want, false)
}

/// Record in the rig log how long the kill took to land after the ack
/// that triggered it: the transactions after K must outlast it.
pub(crate) fn note_kill_latency(rig: &mut Rig, ack: trigger::Ack, kill_t: u64) -> Result<()> {
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "kill latency: ack {} at {}, kill at {kill_t}: {} us",
            ack.seq,
            ack.t,
            kill_t.saturating_sub(ack.t) / 1000
        ),
    })
    .map(drop)
}

/// PRD invariant 4 on the rig side: the capture shows no two nodes
/// emitting the guest's frames in turn (A, B, A). The checker only sees
/// frames after the kill; this covers the whole run, before the kill
/// included.
pub(crate) fn single_emitter(seen: &[Seen]) -> Result<()> {
    match capture::two_emitters(seen, GUEST_MAC) {
        None => Ok(()),
        Some(e) => Err(format!(
            "two emitters of the guest's frames: {} at {}, then {} at {}, then {} again at {}",
            e.a, e.a_t1, e.b, e.b_t, e.a, e.a_t2
        )),
    }
}

/// TCP port the migration target listens on, on the standby's
/// replication address.
const MIGRATION_PORT: u16 = 4444;
/// Bounds a migration from its start to the target loaded. A 128 MiB
/// guest takes well under a second; this only catches a stuck one.
const MIGRATION_TIMEOUT: Duration = Duration::from_secs(30);
const MIGRATION_POLL: Duration = Duration::from_millis(5);
pub(crate) use crate::promote::ANNOUNCE_SELF;
/// Query timeout of the planted no-announce run. The quiet guest emits
/// nothing until its ARP neighbour probe, 5 s (Linux
/// delay_first_probe_time) after its last frame; the client's reply
/// timeout plus this must end well before that, or the probe relearns the
/// switch and the query reaches the standby.
const QUIET_QUERY_TIMEOUT_MS: u64 = 1000;

/// What the migration journey does at promotion, and the planted bugs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variant {
    /// Promotion is `cont` plus `announce-self` on the target (QEMU's
    /// default rounds): a RARP and the guest's gratuitous ARP move the
    /// guest's MAC at the switch to the standby's port.
    Stock,
    /// Planted: promotion without `announce-self`. The primary's switch
    /// port stays up (a cut is a tc drop, not a link-down that would flush
    /// the bridge's learned MACs), so the switch keeps sending the guest's
    /// traffic to the dead primary. The client holds after ack K until
    /// promotion, so the guest has nothing in flight and nothing of its
    /// own to send when it moves; the client times out, and the query (run
    /// within the guest's quiet window) cannot reach the standby.
    NoAnnounce,
    /// Planted rig bug: after the switchover both copies run (the source
    /// resumed) and both announce, before the kill. The checker only looks
    /// after the kill; the rig's single-emitter check must flag it.
    SourceResumed,
}

/// Times and QEMU replies of one migration and promotion, for the
/// `migration` artifact: the first baseline numbers for the PoCs.
struct Migrated {
    /// When the rig issued `migrate` (CLOCK_REALTIME ns).
    migrate_t: u64,
    /// When the rig saw the source `completed` and the target loaded.
    loaded_t: u64,
    source_query: String,
    source_params: String,
    target_params: String,
}

/// Live-migrate the guest from the primary to the paused target on the
/// standby over the replication link with stock QEMU. Returns once the
/// source reports `completed` (and is `postmigrate`) and the target has
/// loaded it and is `paused`: from then on neither runs the guest.
fn live_migrate(rig: &mut Rig, uri: &str) -> Result<Migrated> {
    let source_params = rig.qmp(PRIMARY, r#"{"execute": "query-migrate-parameters"}"#)?;
    let migrate_t = now_ns();
    rig.qmp(
        PRIMARY,
        &format!(r#"{{"execute": "migrate", "arguments": {{"uri": "{uri}"}}}}"#),
    )?;
    let deadline = Instant::now() + MIGRATION_TIMEOUT;
    let source_query = loop {
        let q = rig.qmp(PRIMARY, r#"{"execute": "query-migrate"}"#)?;
        match qmp::field(&q, "status")? {
            "completed" => break q,
            "failed" | "cancelled" | "cancelling" => {
                return Err(format!("migration to {uri} ended: {q}"));
            }
            _ if Instant::now() > deadline => {
                return Err(format!(
                    "migration to {uri} not completed within {MIGRATION_TIMEOUT:?}: {q}"
                ));
            }
            _ => thread::sleep(MIGRATION_POLL),
        }
    };
    let s = rig.qmp(PRIMARY, r#"{"execute": "query-status"}"#)?;
    ensure(qmp::field(&s, "status")? == "postmigrate", || {
        format!("source after the migration: {s}")
    })?;
    let loaded_t = loop {
        let s = rig.qmp(STANDBY, r#"{"execute": "query-status"}"#)?;
        match qmp::field(&s, "status")? {
            "paused" => break now_ns(),
            "inmigrate" if Instant::now() <= deadline => thread::sleep(MIGRATION_POLL),
            _ => {
                let q = rig.qmp(STANDBY, r#"{"execute": "query-migrate"}"#)?;
                return Err(format!(
                    "migration target on {STANDBY} not loaded and paused: {s} {q}"
                ));
            }
        }
    };
    let target_params = rig.qmp(STANDBY, r#"{"execute": "query-migrate-parameters"}"#)?;
    Ok(Migrated {
        migrate_t,
        loaded_t,
        source_query,
        source_params,
        target_params,
    })
}

/// Rig-side times of a migration journey, ns since the epoch.
struct Times {
    ack_k: u64,
    kill: u64,
    promoted: u64,
    /// `announce-self` returned (its first round is sent before it does).
    announced: Option<u64>,
    /// The client was released from its hold.
    released: Option<u64>,
}

/// The `migration` artifact: QEMU's own numbers (query-migrate on the
/// source: downtime, total time, transferred bytes), the rig's times of
/// each step, how the traffic moved, the gap in service, and the raw
/// replies.
fn render_migration(
    m: &Migrated,
    times: &Times,
    uri: &str,
    tk: &capture::Takeover,
    last_primary_reply: Option<u64>,
) -> Result<String> {
    let q = &m.source_query;
    let opt = |v: Option<u64>| v.map_or("none".to_string(), |t| t.to_string());
    let gap = match (last_primary_reply, tk.first_reply_t) {
        (Some(a), Some(b)) => b.saturating_sub(a).to_string(),
        _ => "none".to_string(),
    };
    Ok(format!(
        "bennu-migration 2\n\
         uri {uri}\n\
         target-announce-rounds {}\n\
         downtime-ms {}\n\
         total-time-ms {}\n\
         setup-time-ms {}\n\
         ram-transferred-bytes {}\n\
         ram-total-bytes {}\n\
         ack-k-t {}\n\
         migrate-t {}\n\
         loaded-t {}\n\
         kill-t {}\n\
         promoted-t {}\n\
         announce-t {}\n\
         client-released-t {}\n\
         service-gap-ns {gap}\n\
         takeover-rarp {}\n\
         takeover-rarp-before-reply {}\n\
         takeover-arp-before-reply {}\n\
         takeover-other-before-reply {}\n\
         takeover-first-frame-t {}\n\
         takeover-first-reply-t {}\n\
         takeover-replies {}\n\
         takeover-replies-from-others {}\n\
         source-query-migrate {q}\n\
         source-migrate-parameters {}\n\
         target-migrate-parameters {}\n",
        qmp::field_u64(&m.target_params, "announce-rounds")?,
        qmp::field_u64(q, "downtime")?,
        qmp::field_u64(q, "total-time")?,
        qmp::field_u64(q, "setup-time")?,
        qmp::field_u64(q, "transferred")?,
        qmp::field_u64(q, "total")?,
        times.ack_k,
        m.migrate_t,
        m.loaded_t,
        times.kill,
        times.promoted,
        opt(times.announced),
        opt(times.released),
        tk.rarp,
        tk.rarp_before_reply,
        tk.arp_before_reply,
        tk.other_before_reply,
        opt(tk.first_frame_t),
        opt(tk.first_reply_t),
        tk.replies,
        tk.replies_from_others,
        m.source_params,
        m.target_params,
    ))
}

/// The migration journey (positive control, TESTING.md "Prove the check
/// bites", Rig), shaped like the PoC failover: the guest boots on the
/// primary; on the standby a migration target with the same command line
/// plus `-S -incoming defer` waits, with announce-rounds 0 so it stays
/// silent while loaded and paused.
///
/// On the client's K-th ack (K from the start of the run) the rig
/// live-migrates the guest over the replication link with stock QEMU and
/// waits until the source is `postmigrate` and the target loaded and
/// `paused`: from then on nobody runs the guest. Then it kills the
/// primary (links cut, `kill primary after-ack K`, SIGKILL, `dead`), and
/// only then promotes the standby: `cont`, `promoted standby`, and
/// `announce-self`. So the standby emits nothing before the kill,
/// `promoted` is true when logged, and failover latency measures a real
/// outage. The `migration` artifact records every step's time and the
/// service gap seen at the switch.
///
/// The verdict must be the one `acceptance/journey.expected` gives the
/// scenario. [`Variant::SourceResumed`] is not judged by the checker: the
/// rig's single-emitter check must flag it.
fn migration(out: &Path, seed: u64, scenario: &str, variant: Variant) -> Result<()> {
    let want = match variant {
        Variant::SourceResumed => None,
        _ => Some(journey_case(JOURNEY_EXPECTED, scenario)?),
    };
    let reply_timeout_ms = match variant {
        Variant::NoAnnounce => REPLY_TIMEOUT_MS,
        Variant::Stock | Variant::SourceResumed => POSITIVE_REPLY_TIMEOUT_MS,
    };
    let sched = journey_setup(
        out,
        seed,
        scenario,
        reply_timeout_ms,
        if variant == Variant::NoAnnounce {
            HoldAt::KillAck
        } else {
            HoldAt::None
        },
    )?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let boot = rig.boot_vm(
        PRIMARY,
        GUEST_IP,
        GUEST_MAC,
        crate::qemu::Knobs::default(),
        None,
    )?;
    rig.start_incoming(
        STANDBY,
        GUEST_IP,
        GUEST_MAC,
        crate::qemu::Knobs::default(),
        None,
    )?;
    let cmdline = |n: &str| {
        fs::read_to_string(out.join(format!("vm-{n}/qemu.cmdline")))
            .map_err(|e| format!("vm-{n}/qemu.cmdline: {e}"))
    };
    let (p, s) = (cmdline(PRIMARY)?, cmdline(STANDBY)?);
    ensure(s == p.replace('\n', " -S -incoming defer\n"), || {
        format!("target command line is not the source's plus -S -incoming defer:\n{p}{s}")
    })?;
    // Silent while loaded and paused: QEMU announces when an incoming
    // migration finishes loading, autostart or not.
    rig.qmp(
        STANDBY,
        r#"{"execute": "migrate-set-parameters", "arguments": {"announce-rounds": 0}}"#,
    )?;
    let repl = topo::addr(STANDBY, topo::Segment::Repl).expect("standby has a repl address");
    let uri = format!("tcp:{repl}:{MIGRATION_PORT}");
    rig.qmp(
        STANDBY,
        &format!(r#"{{"execute": "migrate-incoming", "arguments": {{"uri": "{uri}"}}}}"#),
    )?;
    let manifest = journey_manifest(out, &harness, &sched, &[STANDBY], None)?;
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "seed {seed}, {scenario}: guest booted on {PRIMARY} in {} ms; \
             paused migration target waits on {STANDBY} at {uri}; {variant:?}",
            boot.as_millis()
        ),
    })?;
    if sched.repl_netem.delay_us > 0 {
        rig.netem("primary-repl", sched.repl_netem.delay_us)?;
    }
    let release = out.join("client-release");
    let hold =
        (variant == Variant::NoAnnounce).then_some((sched.kill_after_ack, release.as_path()));
    let mut client = spawn_journey_client(
        &mut rig,
        &harness,
        out,
        &manifest,
        &sched,
        reply_timeout_ms,
        hold,
    )?;
    let ack = wait_kill_ack(&mut rig, &mut client, out, &sched)?;
    let migrated = match live_migrate(&mut rig, &uri) {
        Ok(m) => m,
        Err(e) => {
            let _ = client.kill();
            return Err(e);
        }
    };
    // The client must still be running at the kill, or the run proves
    // nothing (client-idle-after-kill): the transactions after K must
    // outlast the migration. Fail here, naming the cause.
    if let Some(st) = client.try_wait().map_err(|e| format!("client: {e}"))? {
        return Err(format!(
            "client ended ({st}) during the migration ({} ms after ack K): \
             the schedule's transactions after K do not cover it",
            (migrated.loaded_t.saturating_sub(ack.t)) / 1_000_000
        ));
    }
    if variant == Variant::SourceResumed {
        for node in [STANDBY, PRIMARY] {
            rig.qmp(node, r#"{"execute": "cont"}"#)?;
            rig.qmp(node, ANNOUNCE_SELF)?;
        }
    }
    let kill_t = rig.kill_node(PRIMARY, Some(ack.seq))?;
    note_kill_latency(&mut rig, ack, kill_t)?;
    if variant != Variant::SourceResumed {
        rig.qmp(STANDBY, r#"{"execute": "cont"}"#)?;
    }
    let promoted_t = rig.event(|t| RigEvent::Promoted {
        t,
        node: STANDBY.to_string(),
        seen: None,
    })?;
    let announced = match variant {
        Variant::Stock => {
            rig.qmp(STANDBY, ANNOUNCE_SELF)?;
            Some(now_ns())
        }
        _ => None,
    };
    let released = match hold {
        Some((_, p)) => {
            write_new(p, "released\n")?;
            Some(now_ns())
        }
        None => None,
    };
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "ack {} at {}; migrate at {}; source completed and target paused at {}; \
             kill at {kill_t}; promoted at {promoted_t}; announce {}; client released {}",
            ack.seq,
            ack.t,
            migrated.migrate_t,
            migrated.loaded_t,
            announced.map_or("none".into(), |t| t.to_string()),
            released.map_or("none".into(), |t| t.to_string()),
        ),
    })?;
    let status = client.wait().map_err(|e| format!("client wait: {e}"))?;
    say(&format!(
        "{scenario}: seed {seed}: migrated on ack {} of {}, primary killed, {STANDBY} promoted; \
         client {status}",
        sched.kill_after_ack, sched.transactions
    ));
    let query_timeout = (variant == Variant::NoAnnounce).then_some(QUIET_QUERY_TIMEOUT_MS);
    query_node(&mut rig, &harness, out, STANDBY, query_timeout)?;
    // The query's own stamp: its process may exit much later on a loaded
    // host (it syncs the file), and the plant check is about the query.
    let query_done = {
        let text = fs::read_to_string(out.join("query")).map_err(|e| format!("query: {e}"))?;
        bennu_harness::query::QueryResult::parse(&text, "query")
            .map_err(|e| e.to_string())?
            .done
    };
    let seen = rig.stop_captures()?;
    rig.write_guest_frames(&seen, &[PRIMARY, STANDBY])?;
    let tk = capture::takeover(&seen, GUEST_MAC, CLIENT_IP, STANDBY, migrated.migrate_t);
    let last_primary = capture::last_reply(&seen, GUEST_MAC, CLIENT_IP, PRIMARY);
    let times = Times {
        ack_k: ack.t,
        kill: kill_t,
        promoted: promoted_t,
        announced,
        released,
    };
    let text = render_migration(&migrated, &times, &uri, &tk, last_primary)?;
    write_new(&out.join("migration"), &text)?;
    let num = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
            .unwrap_or("?")
            .to_string()
    };
    say(&format!(
        "{scenario}: QEMU reports downtime {} ms, total {} ms, {} bytes transferred; \
         ack K to kill {} ms; service gap {} ns; before its first reply the standby sent \
         {} RARP, {} ARP, {} other",
        num("downtime-ms"),
        num("total-time-ms"),
        num("ram-transferred-bytes"),
        kill_t.saturating_sub(ack.t) / 1_000_000,
        num("service-gap-ns"),
        tk.rarp_before_reply,
        tk.arp_before_reply,
        tk.other_before_reply,
    ));
    let Some(want) = want else {
        // SourceResumed: the plant must be caught, naming both nodes.
        let e = capture::two_emitters(&seen, GUEST_MAC)
            .ok_or("planted resumed source was not flagged as a second emitter")?;
        let mut pair = [e.a.as_str(), e.b.as_str()];
        pair.sort();
        ensure(pair == [PRIMARY, STANDBY], || {
            format!("flagged the wrong nodes: {e:?}")
        })?;
        say(&format!(
            "{scenario}: single-emitter check flags it: {} at {}, {} at {}, {} again at {}",
            e.a, e.a_t1, e.b, e.b_t, e.a, e.a_t2
        ));
        return Ok(());
    };
    single_emitter(&seen)?;
    // Nothing from the standby before the kill: it was paused.
    ensure(tk.first_frame_t.is_none_or(|t| t >= kill_t), || {
        format!(
            "{STANDBY} emitted at {:?}, before the kill at {kill_t}",
            tk.first_frame_t
        )
    })?;
    match variant {
        // The standby announced itself (a pending reply may go out at `cont`,
        // before the announce: the counters before the first reply record
        // which came first), and afterwards the client's replies came from
        // the standby's uplink only.
        Variant::Stock => {
            ensure(tk.rarp > 0, || {
                format!("no RARP from {STANDBY} after its promotion: {tk:?}")
            })?;
            ensure(tk.replies > 0 && tk.replies_from_others == 0, || {
                format!(
                    "after the switchover: {} replies via {STANDBY}-up, {} via other uplinks",
                    tk.replies, tk.replies_from_others
                )
            })?;
        }
        // The plant held: the standby emitted nothing until the query was
        // over, so nothing but an announce could have relearned the switch.
        Variant::NoAnnounce => ensure(tk.first_frame_t.is_none_or(|t| t > query_done), || {
            format!("plant void: {STANDBY} emitted before the query ended ({query_done}): {tk:?}")
        })?,
        Variant::SourceResumed => unreachable!("returned above"),
    }
    judge_journey(out, &harness, &want, true)
}

/// Run the ID query against `node` from the client namespace, writing
/// `query` into the run directory. A query that did not complete is
/// evidence too (`error` in the file, exit 1); anything else is an error.
pub(crate) fn query_node(
    rig: &mut Rig,
    harness: &Path,
    out: &Path,
    node: &str,
    timeout_ms: Option<u64>,
) -> Result<()> {
    query_node_to(rig, harness, &out.join("query"), node, timeout_ms)
}

/// [`query_node`] with the query result written to `path`.
pub(crate) fn query_node_to(
    rig: &mut Rig,
    harness: &Path,
    path: &Path,
    node: &str,
    timeout_ms: Option<u64>,
) -> Result<()> {
    let exe = harness.to_string_lossy().into_owned();
    let server = format!("{GUEST_IP}:{}", topo::GUEST_PORT_TCP);
    let path = path.to_string_lossy().into_owned();
    let timeout = timeout_ms.map(|t| t.to_string());
    let mut argv = vec![
        exe.as_str(),
        "query",
        "--server",
        &server,
        "--node",
        node,
        "--out",
        &path,
    ];
    if let Some(t) = &timeout {
        argv.extend(["--timeout-ms", t]);
    }
    let q = rig
        .spawn(CLIENT, &argv)?
        .wait_with_output()
        .map_err(|e| format!("query wait: {e}"))?;
    match q.status.code() {
        Some(0) | Some(1) => Ok(()),
        _ => Err(format!(
            "bennu-harness query {}: {}",
            q.status,
            String::from_utf8_lossy(&q.stderr)
        )),
    }
}

/// Build a full rig, say so in `ready`, then wait to be killed: the target
/// of the teardown check. Gives up after [`HOLD_LIMIT`], so a selftest that
/// dies before killing it leaves nothing running for long.
fn hold(out: &Path) -> Result<()> {
    let mut rig = Rig::build(out)?;
    rig.place_guest(PRIMARY, GUEST_IP, GUEST_MAC, true)?;
    rig.place_guest(STANDBY, OTHER_GUEST_IP, OTHER_GUEST_MAC, false)?;
    write_new(&out.join("ready"), "ready\n")?;
    thread::sleep(HOLD_LIMIT);
    Err(format!("hold: not killed within {HOLD_LIMIT:?}"))
}

const HOLD_LIMIT: Duration = Duration::from_secs(120);

/// A reply to a datagram sent just before a cut may land just after it;
/// the one-way checks start this long after the cut.
const CUT_GRACE: Duration = Duration::from_millis(20);

const ICMP: u8 = 1;
const TCP: u8 = 6;

/// While `primary-up` was cut, nothing crossed it either way, judged by
/// traffic on the far side of the cut: the client answered no chatter
/// (its ICMP port-unreachables, captured on client-up, show node -> switch
/// leaks) and the guest answered no probe (its TCP replies, captured in
/// front of the cut, show switch -> node leaks). Before the cut both
/// signals must be present, or their absence during it proves nothing.
fn cut_blocks_both_directions(seen: &[Seen], cut_t: u64, restore_t: u64) -> Result<()> {
    let count = |from: &str, proto: u8, src: Ipv4Addr, dst: Ipv4Addr, w: (u64, u64)| {
        seen.iter()
            .filter(|s| s.node == from && (w.0..w.1).contains(&s.t))
            .filter(|s| s.headers.ip_proto == Some(proto) && s.headers.ipv4 == Some((src, dst)))
            .count()
    };
    let grace = CUT_GRACE.as_nanos() as u64;
    let (before, during) = ((0, cut_t), (cut_t + grace, restore_t));
    let icmp = |w| count(CLIENT, ICMP, CLIENT_IP, GUEST_IP, w);
    let tcp = |w| count(PRIMARY, TCP, GUEST_IP, CLIENT_IP, w);
    ensure(icmp(before) > 0 && tcp(before) > 0, || {
        format!(
            "no baseline before the cut: client ICMP {}, guest TCP {}",
            icmp(before),
            tcp(before)
        )
    })?;
    ensure(icmp(during) == 0, || {
        format!(
            "node -> switch leak: client answered {} chatter datagrams through the cut",
            icmp(during)
        )
    })?;
    ensure(tcp(during) == 0, || {
        format!(
            "switch -> node leak: guest answered the probe with {} TCP frames through the cut",
            tcp(during)
        )
    })?;
    say("capture: the cut blocked both directions (no client ICMP, no guest TCP while cut)");
    Ok(())
}

/// Transactions per guest run: enough to show the path, cheap enough for
/// the gate.
const GUEST_TXNS: u64 = 50;

/// One client run against the guest at `ip`, then its ID query and the
/// exact comparison, all written to `dir`. Returns the nonce, the `ids`
/// output and its exit code.
fn transactions(
    rig: &mut Rig,
    harness: &Path,
    dir: &Path,
    ip: Ipv4Addr,
    node: &str,
) -> Result<(String, String, Option<i32>)> {
    fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = |f: &str| dir.join(f).to_string_lossy().into_owned();
    let exe = harness.to_string_lossy().into_owned();
    let server = format!("{ip}:{}", topo::GUEST_PORT_TCP);
    let nonce = text::fmt_nonce(fresh_nonce(harness)?);
    let count = GUEST_TXNS.to_string();
    let client = rig.spawn_logged(
        CLIENT,
        &[
            &exe,
            "client",
            "--server",
            &server,
            "--nonce",
            &nonce,
            "--count",
            &count,
            "--log",
            &p("client.log"),
            "--interval-ms",
            "0",
        ],
        &dir.join("client.stderr"),
    )?;
    let st = client
        .wait_with_output()
        .map_err(|e| format!("client wait: {e}"))?
        .status;
    ensure(st.success(), || {
        format!(
            "client against {node} ({server}) {st}: {}",
            fs::read_to_string(dir.join("client.stderr")).unwrap_or_default()
        )
    })?;
    rig.run(
        CLIENT,
        &[
            &exe,
            "query",
            "--server",
            &server,
            "--node",
            node,
            "--out",
            &p("query"),
        ],
    )?;
    // A freshly booted guest holds only this run's records; `ids` ignores
    // other nonces, so check that here.
    let q = fs::read_to_string(dir.join("query")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let foreign: Vec<&str> = q
        .lines()
        .filter(|l| l.starts_with("record ") && !l.starts_with(&format!("record {nonce} ")))
        .collect();
    ensure(foreign.is_empty(), || {
        format!("fresh guest on {node} holds records of other runs: {foreign:?}")
    })?;
    let ids = Command::new(harness)
        .args([
            "ids",
            "--client-log",
            &p("client.log"),
            "--query",
            &p("query"),
        ])
        .output()
        .map_err(|e| format!("bennu-harness ids: {e}"))?;
    let text = String::from_utf8_lossy(&ids.stdout).into_owned();
    write_new(&dir.join("ids"), &text)?;
    Ok((nonce, text, ids.status.code()))
}

/// What each guest run must give: `acceptance/guest.expected`, compiled
/// in so the rig cannot run against a different expectation.
const GUEST_EXPECTED: &str = include_str!("../../../acceptance/guest.expected");

/// One line of `acceptance/guest.expected`.
#[derive(Debug, PartialEq, Eq)]
struct GuestCase {
    run: String,
    forget_seq: Option<u64>,
    exit: i32,
    /// With `<nonce>` and `<count>` still in it.
    stdout: String,
}

fn guest_cases(text: &str) -> Result<Vec<GuestCase>> {
    let mut cases = Vec::new();
    for l in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let bad = || format!("acceptance/guest.expected: bad line '{l}'");
        let mut w = l.splitn(4, ' ');
        let (run, forget, exit, stdout) = (w.next(), w.next(), w.next(), w.next());
        let (Some(run), Some(forget), Some(exit), Some(stdout)) = (run, forget, exit, stdout)
        else {
            return Err(bad());
        };
        cases.push(GuestCase {
            run: run.to_string(),
            forget_seq: match forget {
                "-" => None,
                s => Some(s.parse().map_err(|_| bad())?),
            },
            exit: exit.parse().map_err(|_| bad())?,
            stdout: stdout.to_string(),
        });
    }
    // The rig runs one guest per node: an honest one, then a planted one.
    match cases.as_slice() {
        [h, p] if h.forget_seq.is_none() && p.forget_seq.is_some() => Ok(cases),
        _ => Err(format!(
            "acceptance/guest.expected: want an honest run, then a planted one; got {cases:?}"
        )),
    }
}

/// AC: the reference guest boots under KVM, serves transactions over
/// virtio-net, and its ID query lists exactly the IDs acknowledged in the
/// run. Biting: a guest planted to forget an acknowledged ID is caught,
/// naming that ID. Expected results: `acceptance/guest.expected`.
fn guest(out: &Path) -> Result<()> {
    let cases = guest_cases(GUEST_EXPECTED)?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let placed = [
        (PRIMARY, GUEST_IP, GUEST_MAC),
        (STANDBY, OTHER_GUEST_IP, OTHER_GUEST_MAC),
    ];
    let mut boots = Vec::new();
    for (c, (node, ip, mac)) in cases.iter().zip(placed) {
        let knobs = crate::qemu::Knobs {
            forget_seq: c.forget_seq,
            ..crate::qemu::Knobs::default()
        };
        let d = rig.boot_vm(node, ip, mac, knobs, None)?;
        boots.push(format!("{node} ({}) {} ms", c.run, d.as_millis()));
    }
    let boots = format!(
        "boot to listening: {} ({} MiB RAM)",
        boots.join(", "),
        crate::qemu::RAM_MIB
    );
    rig.event(|t| RigEvent::Note {
        t,
        text: boots.clone(),
    })?;
    say(&format!("guest: {boots}"));

    // The honest run must not carry the planted bug in any form.
    let honest_vm = out.join(format!("vm-{PRIMARY}"));
    let cmdline = fs::read_to_string(honest_vm.join("qemu.cmdline"))
        .map_err(|e| format!("{}: {e}", honest_vm.display()))?;
    let console = fs::read_to_string(honest_vm.join("console.log"))
        .map_err(|e| format!("{}: {e}", honest_vm.display()))?;
    ensure(
        !cmdline.contains("bennu_forget_seq") && !console.contains("PLANTED"),
        || format!("honest guest on {PRIMARY} carries the planted bug:\n{cmdline}{console}"),
    )?;

    for (c, (node, ip, _)) in cases.iter().zip(placed) {
        let (nonce, ids, code) = transactions(&mut rig, &harness, &out.join(&c.run), ip, node)?;
        let want = c
            .stdout
            .replace("<nonce>", &nonce)
            .replace("<count>", &GUEST_TXNS.to_string())
            + "\n";
        ensure(code == Some(c.exit) && ids == want, || {
            format!(
                "{} guest on {node}: want exit {} and '{want}', got {code:?}: {ids}",
                c.run, c.exit
            )
        })?;
        say(&format!("guest: {} run on {node}: {}", c.run, ids.trim()));
    }

    // The replies crossed each node's uplink from the VM's MAC: the
    // traffic went through virtio-net and the tap, not around them.
    let seen = rig.stop_captures()?;
    for (node, _, mac) in placed {
        let n = seen
            .iter()
            .filter(|s| s.node == node && s.headers.src_mac == mac)
            .count();
        ensure(n > 0, || {
            format!("no frames from {} captured on {node}", topo::fmt_mac(mac))
        })?;
    }
    say("guest: captures show both VMs' frames on their own node's uplink");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_expectations_parse() {
        let cases = guest_cases(GUEST_EXPECTED).unwrap();
        assert_eq!(cases[0].run, "honest");
        assert_eq!(cases[1].forget_seq, Some(17));
        assert!(cases[1].stdout.contains("<nonce>:17"));
    }

    #[test]
    fn guest_expectations_must_be_honest_then_planted() {
        assert!(guest_cases("planted 3 1 x\nhonest - 0 y\n").is_err());
        assert!(guest_cases("honest - 0 y\n").is_err());
        assert!(guest_cases("honest - 0\nplanted 3 1 x\n").is_err());
        assert!(guest_cases("honest - zero y\nplanted 3 1 x\n").is_err());
    }

    #[test]
    fn journey_expectations_cover_every_journey() {
        let real = journey_case(JOURNEY_EXPECTED, "unprotected").unwrap();
        assert_eq!(real.kind, Kind::Fail);
        assert_eq!(real.codes, [Code::ReplyTimeout, Code::NoPromotedNode]);
        let noop = journey_case(JOURNEY_EXPECTED, "unprotected-noop-kill").unwrap();
        assert_eq!(noop.kind, Kind::Invalid);
        assert_eq!(noop.codes, [Code::PrimaryEmittedAfterKill]);
        assert!(NAMES.contains(&"unprotected") && NAMES.contains(&"unprotected-noop-kill"));
        let migration = journey_case(JOURNEY_EXPECTED, "migration").unwrap();
        assert_eq!((migration.kind, migration.codes.len()), (Kind::Pass, 0));
        let off = journey_case(JOURNEY_EXPECTED, "migration-no-announce").unwrap();
        assert_eq!(off.kind, Kind::Fail);
        assert_eq!(off.codes, [Code::ReplyTimeout, Code::QueryFailed]);
        assert!(NAMES.contains(&"migration") && NAMES.contains(&"migration-no-announce"));
        let poc = journey_case(JOURNEY_EXPECTED, "poc").unwrap();
        assert_eq!((poc.kind, poc.codes.len()), (Kind::Pass, 0));
        let early = journey_case(JOURNEY_EXPECTED, "poc-early-release").unwrap();
        assert_eq!(early.kind, Kind::Fail);
        assert_eq!(early.codes, [Code::ReplyTimeout, Code::MissingId]);
        assert!(NAMES.contains(&"poc") && NAMES.contains(&"poc-early-release"));
        let a2 = journey_case(JOURNEY_EXPECTED, "poc-a2").unwrap();
        assert_eq!((a2.kind, a2.codes.len()), (Kind::Pass, 0));
        let a2_early = journey_case(JOURNEY_EXPECTED, "poc-a2-early-release").unwrap();
        assert_eq!(a2_early.kind, Kind::Fail);
        assert!(a2_early.codes.contains(&Code::MissingId));
        assert!(NAMES.contains(&"poc-a2") && NAMES.contains(&"poc-a2-early-release"));
    }

    #[test]
    fn journey_expectations_reject_bad_lines() {
        let err = |text: &str| journey_case(text, "a").unwrap_err();
        assert!(err("").contains("0 lines"));
        assert!(err("a FAIL no-promoted-node\na FAIL no-promoted-node\n").contains("2 lines"));
        assert!(err("a MAYBE no-promoted-node\n").contains("unknown verdict"));
        assert!(err("a FAIL no-promoted-nodes\n").contains("unknown reason code"));
        assert!(err("a FAIL\n").contains("do not give"));
        assert!(err("a PASS no-promoted-node\n").contains("do not give"));
        assert!(err("a INVALID no-promoted-node\n").contains("do not give"));
        assert!(err("a FAIL no-promoted-node no-kill\n").contains("do not give"));
        assert!(err("a\n").contains("want <scenario>"));
        assert_eq!(journey_case("a PASS\n", "a").unwrap().kind, Kind::Pass);
    }

    const UNPROTECTED_VERDICT: &str = "bennu-verdict 2\nverdict FAIL\n\
        reason reply-timeout seq 13: reply: io: Resource temporarily unavailable\n\
        reason no-promoted-node\nacks 12\nacks-before-kill 12\nfailover-latency-ns none\n";

    /// The comparison is the journey's whole assertion: each way of
    /// weakening it (verdict only, reason set, exit code) is a case here.
    #[test]
    fn journey_mismatch_wants_verdict_every_reason_in_order_and_exit() {
        let want = journey_case(JOURNEY_EXPECTED, "unprotected").unwrap();
        assert_eq!(journey_mismatch(&want, Some(1), UNPROTECTED_VERDICT), None);
        let invalid = "bennu-verdict 2\nverdict INVALID\n\
            reason primary-emitted-after-kill 5 frames\nacks 30\nacks-before-kill 12\n\
            failover-latency-ns 9000000\n";
        let e = journey_mismatch(&want, Some(2), invalid).unwrap();
        assert!(
            e.contains("got INVALID [\"primary-emitted-after-kill\"]"),
            "{e}"
        );
        let one_reason = UNPROTECTED_VERDICT.replace("reason no-promoted-node\n", "");
        assert!(journey_mismatch(&want, Some(1), &one_reason).is_some());
        let extra = UNPROTECTED_VERDICT.replace(
            "reason no-promoted-node\n",
            "reason no-promoted-node\nreason missing-id x\n",
        );
        assert!(journey_mismatch(&want, Some(1), &extra).is_some());
        let swapped = UNPROTECTED_VERDICT
            .replace("reason no-promoted-node\n", "")
            .replace("verdict FAIL\n", "verdict FAIL\nreason no-promoted-node\n");
        assert!(journey_mismatch(&want, Some(1), &swapped).is_some());
        // A crashed checker: right text cannot come with the wrong exit.
        assert!(journey_mismatch(&want, Some(70), UNPROTECTED_VERDICT).is_some());
        assert!(journey_mismatch(&want, None, UNPROTECTED_VERDICT).is_some());
        let e = journey_mismatch(&want, Some(70), "").unwrap();
        assert!(e.contains("does not parse"), "{e}");
        // Mixed classes do not parse as a verdict at all.
        let mixed = UNPROTECTED_VERDICT.replace(
            "reason no-promoted-node\n",
            "reason no-promoted-node\nreason no-kill\n",
        );
        let e = journey_mismatch(&want, Some(1), &mixed).unwrap();
        assert!(e.contains("does not parse"), "{e}");
    }
}
