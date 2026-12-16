//! The command-line front end of both binaries: `bennu-rig` (the local
//! namespace rig, every subcommand) and `bennu` (the shipping binary: the
//! node agent, the witness and the roles the node runs, [`Prog::Shipping`]).
//! Built without the `plants` feature, `--plant` and the node config's
//! `plant` are refused, and the plant branches fold away ([`crate::PLANTS`]).

use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use crate::end::End;
use crate::{holder, scenarios, schedule, selftest, topology};
use bennu_wire::{Frame, Store};

const USAGE: &str = "\
usage:
  bennu-rig selftest --out DIR [--seed N] [--jobs N]
      every rig check (needs /dev/kvm and user namespaces), N at a time
      (default 4); exit 0 if all pass
  bennu-rig scenario NAME --out DIR [--seed N]
      one scenario in its own holder; NAME: links, move, capture, hold, and
      with a VM ($BENNU_GUEST under $QEMU_BIN): guest, unprotected,
      unprotected-noop-kill, migration, migration-no-announce, gate,
      gate-early-release; and gate-kernel (output gate, sch_plug); the PoC
      journeys (poc, poc-a2-*, poc-c-*, poc-d-*), and cut-policy measurement
      runs measure-<periodic|sense|idle|output>-<idle|txn|writer>[-tc], and the
      first reply after a silence, silence-<plain|bg>-<none|walk|set>-<T>s[-early-release]
  bennu-rig qemu-smoke
      start the pinned machine under KVM with $QEMU_BIN, check KVM is on and
      there are no block devices, quit; exit 1 naming what failed
  bennu-rig preflight
      check /dev/kvm, user namespaces and tools; exit 1 naming what is missing
  bennu-rig schedule --seed N
      print the schedule a seed gives
  bennu-rig poc-report DIR...
      PoC-A/A2 measurements (pause, size, hold, failover split) over run dirs
  bennu-rig policy-report DIR...
      PoC-D cut policies: bytes/s, bytes per checkpoint, checkpoints/s, hold,
      pause per policy and workload over measure-<policy>-<workload> run dirs
  bennu-rig silence-report DIR...
      first reply after a silence: cuts and MB/s while silent, the reply's batch,
      first-reply hold and RTT per policy, writer and silence over silence-* run dirs
  bennu-rig eval-report DIR...
      the candidate comparison table (markdown): pause, hold, kill -> next reply,
      MB/s, txn/s and guest work rate per candidate and workload over eval-* run dirs
  bennu-rig hold-split DIR...
      each held frame's hold split over the stages of its cycle (event, cut,
      pause, seal, send, standby commit, ack, release) and the share held
      across two cuts, over eval-* run dirs
  bennu-rig weather-report DIR...
      network weather impact (markdown): verdicts, MB/s, KB per cut, hold p50/p99,
      pause, fault -> promoted and -> next reply per weather-* scenario (dirs <scenario>-<tag>)
  bennu-rig node --config FILE
      the node agent: one per host; from a plain-text config (node.rs) it takes
      its role from the witness's lease, starts QEMU with the output gate and
      the supervisor (primary) or the resident standby and its receiver, and
      replaces a standby that must resync
  bennu-rig ram-diff A B [--limit N]
      full-state oracle, RAM: every differing page of two RAM images by
      guest physical address (q35, RAM below 4 GiB); exit 1 if any differ
  bennu-rig dev-diff A B
      full-state oracle, device state: every differing field of two
      device-state migration streams (QEMU's analyze-migration.py parses
      them); exit 1 if any differ
internal (run by the rig inside its namespaces):
  bennu-rig serve --listen ADDR [--chatter ADDR --tag NODE]
  bennu-rig probe --server ADDR [--timeout-ms 1000]
  bennu-rig emit --from IP --to ADDR --tag T --count N [--bytes 64]
  bennu-rig raw-send HEX...   (raw IPv4 packets, source as given: the forge-* checks)
  bennu-rig ack-stream serve ADDR | read ADDR   (forge-ack's stand-in stream)
  bennu-rig supervise --vm-dir DIR --gate-log FILE --standby ADDR
      --file FILE --log FILE [--ram FILE [--capture delta|cut|cut-checked]]
      [--policy periodic|sense|idle|output(default)|output-bg] [--period-ms N] [--min-gap-ms N]
      [--background-ms N]
      [--gate queue|netlink|tc] [--epochs N --reference FILE]
      [--plant early-release|drop-page|stall-mid-ship|clear-dirty-bit|blind-trigger
               |fail-after-clear|dev-field|release-ahead|dev-delta-base|fail-fused
               |xor-base|release-next]
      [--victim GPA] [--keep-dev DIR] [--fuse yes|no] [--frames no|yes] [--waterlevel no|yes]
      [--pages raw|zlz4|xlz4] [--inflight K] [--preship R,K]
      [--keep-ram DIR] [--crash-point mid-cut|mid-transfer|after-ack]
      [--heartbeat ADDR --heartbeat-ms N [--witness-heartbeat ADDR [--term T --node NAME
        [--unprotected-after MS|never] [--reprotect-ms MS|never] [--start sole]]]]
      [--status FILE] [--check yes]
      checkpoint supervisor, in the primary's namespace; --term: the witness
      term it serves under as NAME, said in a hello before the first batch; a batch
      unacked for MS (default 1000) asks the witness for the next term and, granted,
      serves on unprotected (gate open, standby given up), trying the standby
      address every MS (default 1000) to seed a new standby of the new term; --ram: PoC-A2
      delta batches from that shared RAM file (cut: PoC-C, the fork's
      x-bennu-cut; cut-checked: plus the page compare as a cross-check),
      else PoC-A full checkpoints; --start sole: no standby yet (a promoted node),
      serve on unprotected under --term and seed the first standby that answers;
      --status: the status file (default `status` beside the log); --check yes:
      refuse what the run would refuse and exit, touching nothing
  bennu-rig receive --listen ADDR --dir DIR --log FILE [--ram FILE]
      [--archive DIR]
      [--plant ack-before-publication|promote-before-grant|adopt-term|early-reemit|preship-apply-early]
      [--crash-point after-commit|mid-apply|mid-preship]
      [--heartbeat ADDR --heartbeat-timeout-ms N --vm-dir DIR
       --witness ADDR --term T --node NAME [--journal yes [--inflight K]]
       [--probe IP] [--resave yes]]
      checkpoint receiver, in the standby's namespace; --ram: PoC-A2, apply
      delta batches to that shared RAM file; --heartbeat: promote only once
      the witness granted term T+1; --journal: PoC-J, after the grant and
      promotion re-emit the promoted epoch's frames and inject the journaled ones;
      --probe: one ICMP echo to IP on a timeout before asking the witness;
      --resave: save the loaded device state back at promotion (a compare follows);
      --archive: PoC-I, hard-link each committed record into DIR after its ACK
  bennu-rig witness --listen ADDR --state FILE --log FILE --fence-agent ADDR
      --init-holder NODE [--fence-timeout-ms N] [--holder-timeout-ms N]
      [--plant grant-before-fence|grant-on-claim]
      the witness, in the witness namespace (witness.rs); it also hears the
      primary's heartbeats (UDP, same address) and grants only on its own silence
  bennu-rig fence-agent --listen ADDR [--plant no-cut]
      the fence agent, in the switch namespace, driven by the rig over stdio
  bennu-rig pinger --to IP --log FILE [--interval-ms N]
      ICMP echoes to IP one at a time until killed, one line each in FILE
  bennu-rig claim --witness ADDR --term T --node NAME
      one claim of term T+1; prints the witness's reply
  bennu-rig status --config FILE | --file STATUS
      the node's status file with the ack's age; exit 0 for a standby or a
      protected primary, else 1 (TASK-0142)
Output directories must not exist yet: evidence is never overwritten.";

const SHIPPING_USAGE: &str = "\
usage:
  bennu node --config FILE
      the node agent: one per host (unit bennu-node.service); from a
      plain-text config it takes its role from the witness's lease, starts
      QEMU with the output gate and the supervisor (primary) or the
      resident standby and its receiver
  bennu witness --listen ADDR --state FILE --log FILE --fence-agent ADDR
      --init-holder NODE [--fence-timeout-ms N] [--holder-timeout-ms N]
      the witness, in a third failure domain (unit bennu-witness.service)
  bennu claim --witness ADDR --term T --node NAME
      one claim of term T+1; prints the witness's reply
  bennu status --config FILE | --file STATUS
      the node's status (role, term, phase, newest acked epoch and its
      age); exit 0 for a standby or a protected primary, else 1
internal (run by the node agent): bennu supervise ..., bennu receive ...";

/// Which binary runs: the rig (every subcommand) or the shipping `bennu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prog {
    Rig,
    Shipping,
}

impl Prog {
    fn name(self) -> &'static str {
        match self {
            Prog::Rig => "bennu-rig",
            Prog::Shipping => "bennu",
        }
    }
}

/// The running binary, for messages (set once by [`run`]).
static PROG: OnceLock<Prog> = OnceLock::new();

fn prog() -> &'static str {
    PROG.get().copied().unwrap_or(Prog::Rig).name()
}

/// `bennu-rig`: every subcommand.
pub fn main_rig() -> ExitCode {
    run(Prog::Rig, USAGE, |cmd, rest| {
        shipping(cmd, rest).or_else(|| rig(cmd, rest))
    })
}

/// `bennu`: the shipping subcommands only. A function of its own, so the
/// shipping binary links none of the rig (no journey, no plant word).
pub fn main_shipping() -> ExitCode {
    run(Prog::Shipping, SHIPPING_USAGE, shipping)
}

/// A binary's subcommands: `None` for one it does not have.
type Dispatch = fn(&str, &[String]) -> Option<Result<(), End>>;

fn run(which: Prog, help: &str, dispatch: Dispatch) -> ExitCode {
    let _ = PROG.set(which);
    let usage = |msg: &str| {
        eprintln!("{}: {msg}\n{help}", prog());
        ExitCode::from(64)
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        return usage("missing subcommand");
    };
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        println!("{help}");
        return ExitCode::SUCCESS;
    }
    let Some(r) = dispatch(cmd, rest) else {
        return usage(&format!("unknown subcommand '{cmd}'"));
    };
    if let Err(e) = &r {
        eprintln!("{} {cmd}: {e}", prog());
    }
    ExitCode::from(exit_code(&r))
}

/// The shipping binary's subcommands: the node agent, the witness, and
/// what the node runs as its children (`current_exe`).
fn shipping(cmd: &str, rest: &[String]) -> Option<Result<(), End>> {
    Some(match cmd {
        "node" => cmd_node(rest).map_err(End::from),
        "witness" => cmd_witness(rest).map_err(End::from),
        "supervise" => cmd_supervise(rest).map_err(End::from).and_then(|r| r),
        "receive" => cmd_receive(rest).map_err(End::from).and_then(|r| r),
        "claim" => cmd_claim(rest).map_err(End::from),
        "status" => cmd_status(rest),
        _ => return None,
    })
}

/// The rig's own subcommands.
fn rig(cmd: &str, rest: &[String]) -> Option<Result<(), End>> {
    Some(match cmd {
        "selftest" => cmd_selftest(rest).map_err(End::from),
        "scenario" => cmd_scenario(rest).map_err(End::from),
        "preflight" if rest.is_empty() => holder::preflight().map_err(End::from),
        "qemu-smoke" if rest.is_empty() => cmd_qemu_smoke().map_err(End::from),
        "schedule" => cmd_schedule(rest).map_err(End::from),
        "serve" => cmd_serve(rest).map_err(End::from),
        "probe" => cmd_probe(rest).map_err(End::from),
        "emit" => cmd_emit(rest).map_err(End::from),
        "raw-send" => crate::forge::cmd_raw_send(rest).map_err(End::from),
        "ack-stream" => crate::forge::cmd_ack_stream(rest).map_err(End::from),
        "fence-agent" => cmd_fence_agent(rest).map_err(End::from),
        "pinger" => cmd_pinger(rest).map_err(End::from),
        "poc-report" => cmd_poc_report(rest).map_err(End::from),
        "policy-report" => cmd_policy_report(rest).map_err(End::from),
        "silence-report" => cmd_silence_report(rest).map_err(End::from),
        "eval-report" => cmd_eval_report(rest).map_err(End::from),
        "hold-split" => cmd_hold_split(rest).map_err(End::from),
        "weather-report" => cmd_weather_report(rest).map_err(End::from),
        "ram-diff" => cmd_ram_diff(rest).map_err(End::from),
        "dev-diff" => cmd_dev_diff(rest).map_err(End::from),
        "__inner" => cmd_inner(rest).map_err(End::from),
        "__exhaust-userns" => Err(End::from(holder::exhaust_userns_then_exec(rest))),
        _ => return None,
    })
}

/// The one map from how a command ended to its exit status: what the
/// node agent reads to decide what runs next (node.rs).
fn exit_code(r: &Result<(), End>) -> u8 {
    match r {
        Ok(()) => 0,
        // Every monitor the supervisor holds is the primary's QEMU: one
        // closing is the primary's end (the rig killed it), not an error.
        Err(End::PrimaryGone(_)) => 0,
        // A standby behind released output: start a fresh one.
        Err(End::Resync(_)) => crate::receiver::RESYNC_EXIT,
        // A primary another node took over from: come back as standby.
        Err(End::LostLease(_)) => crate::supervisor::LOST_LEASE_EXIT,
        Err(End::SelfCheck(_) | End::Fatal(_)) => 1,
    }
}

/// Ends the process as [`exit_code`] says: for a role thread that ends
/// it (the standby's detector, which promotes while the main thread
/// still waits on the replication stream).
fn exit_with(r: Result<(), End>) -> ! {
    if let Err(e) = &r {
        eprintln!("{} receive: detector: {e}", prog());
    }
    std::process::exit(exit_code(&r).into())
}

/// `--key value` pairs, each key in `allowed`, at most once.
/// `--crash-point NAME`, if given.
fn crash_point(
    o: &HashMap<String, String>,
) -> Result<Option<crate::crashpoint::CrashPoint>, String> {
    o.get("crash-point")
        .map(|s| crate::crashpoint::CrashPoint::parse(s))
        .transpose()
}

fn options(args: &[String], allowed: &[&str]) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    let mut it = args.iter();
    while let Some(k) = it.next() {
        let key = k
            .strip_prefix("--")
            .filter(|k| allowed.contains(k))
            .ok_or_else(|| format!("unexpected argument '{k}'"))?;
        if key == "plant" && !crate::PLANTS {
            return Err(format!("--plant: {}", crate::NO_PLANTS));
        }
        let v = it.next().ok_or_else(|| format!("--{key} needs a value"))?;
        if out.insert(key.to_string(), v.clone()).is_some() {
            return Err(format!("--{key} given twice"));
        }
    }
    Ok(out)
}

/// `--plant NAME`. Without plants `options` refuses it, and this is a
/// constant `None`, so the plant parsers fold away.
fn plant_opt(o: &HashMap<String, String>) -> Option<&str> {
    if crate::PLANTS {
        o.get("plant").map(String::as_str)
    } else {
        None
    }
}

fn required(o: &HashMap<String, String>, key: &str) -> Result<String, String> {
    o.get(key)
        .cloned()
        .ok_or_else(|| format!("--{key} is required"))
}

fn seed(o: &HashMap<String, String>) -> Result<u64, String> {
    o.get("seed")
        .map_or(Ok(1), |s| s.parse().map_err(|e| format!("--seed {s}: {e}")))
}

fn absolute(p: &str) -> Result<PathBuf, String> {
    std::path::absolute(p).map_err(|e| format!("{p}: {e}"))
}

fn cmd_selftest(args: &[String]) -> Result<(), String> {
    let o = options(args, &["out", "seed", "jobs"])?;
    let jobs = o.get("jobs").map_or(Ok(selftest::JOBS), |s| {
        s.parse::<usize>()
            .ok()
            .filter(|&j| j > 0)
            .ok_or_else(|| format!("--jobs {s}: want a count of at least 1"))
    })?;
    selftest::selftest(&absolute(&required(&o, "out")?)?, seed(&o)?, jobs)
}

/// Preflight, create the output directory, then become the holder.
fn cmd_scenario(args: &[String]) -> Result<(), String> {
    let (name, rest) = args.split_first().ok_or("scenario: missing NAME")?;
    if !scenarios::NAMES.contains(&name.as_str())
        && crate::poc::parse_measure(name).is_err()
        && crate::poc::parse_silence(name).is_err()
        && crate::poc::parse_eval(name).is_err()
        && crate::poc::parse_scale_oracle(name).is_err()
        && !name.starts_with("poc-c-live-seed-oracle-m")
        && crate::rejoin::parse(name).is_err()
        && crate::profile::parse(name).is_err()
        && crate::bench::parse(name).is_err()
        && crate::weather::parse_scenario(name).is_err()
    {
        return Err(format!(
            "unknown scenario '{name}' (known: {})",
            scenarios::NAMES.join(", ")
        ));
    }
    let o = options(rest, &["out", "seed"])?;
    let out = absolute(&required(&o, "out")?)?;
    let seed = seed(&o)?;
    holder::preflight()?;
    crate::rig::create_out_dir(&out)?;
    Err(holder::exec_holder(&[
        name.clone(),
        out.to_string_lossy().into_owned(),
        seed.to_string(),
    ]))
}

/// PID 1 inside the holder.
fn cmd_inner(args: &[String]) -> Result<(), String> {
    let [name, out, seed] = args else {
        return Err("__inner NAME OUT SEED".into());
    };
    let seed = seed.parse().map_err(|e| format!("seed: {e}"))?;
    scenarios::run(name, Path::new(out), seed)?;
    eprintln!("bennu-rig: scenario {name}: ok");
    Ok(())
}

fn cmd_schedule(args: &[String]) -> Result<(), String> {
    let o = options(args, &["seed"])?;
    let s: u64 = required(&o, "seed")?
        .parse()
        .map_err(|e| format!("--seed: {e}"))?;
    let wit = topology::segment_links(topology::Segment::Wit);
    print!("{}", schedule::schedule(s, &wit).render());
    Ok(())
}

fn addr(s: &str) -> Result<SocketAddr, String> {
    s.parse().map_err(|e| format!("address '{s}': {e}"))
}

/// The guest stand-in: the transaction server, optionally sending a UDP
/// datagram "<tag> <n>" to `--chatter` every 10 ms.
fn cmd_serve(args: &[String]) -> Result<(), String> {
    let o = options(args, &["listen", "chatter", "tag"])?;
    let listen = addr(&required(&o, "listen")?)?;
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    if let Some(to) = o.get("chatter") {
        let to = addr(to)?;
        let tag = required(&o, "tag")?;
        let sock = UdpSocket::bind((listen.ip(), 0)).map_err(|e| format!("udp bind: {e}"))?;
        thread::spawn(move || {
            let mut reported = false;
            let mut n = 0u64;
            loop {
                n += 1;
                if let Err(e) = sock.send_to(format!("{tag} {n}").as_bytes(), to) {
                    // Expected while a link is cut; report once, keep going.
                    if !reported {
                        eprintln!("bennu-rig serve: chatter to {to}: {e}");
                        reported = true;
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
    }
    println!("listening {listen}");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    let e = bennu_wire::serve(listener, Arc::new(Mutex::new(Store::new())));
    Err(format!("accept: {e}"))
}

/// Reachability of the guest: connect and run the ID query.
fn cmd_probe(args: &[String]) -> Result<(), String> {
    let o = options(args, &["server", "timeout-ms"])?;
    let server = addr(&required(&o, "server")?)?;
    let ms: u64 = o.get("timeout-ms").map_or(Ok(1000), |s| {
        s.parse().map_err(|e| format!("--timeout-ms: {e}"))
    })?;
    let t = Duration::from_millis(ms);
    let mut s =
        TcpStream::connect_timeout(&server, t).map_err(|e| format!("connect {server}: {e}"))?;
    s.set_read_timeout(Some(t)).map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(t)).map_err(|e| e.to_string())?;
    bennu_wire::write_frame(&mut s, &Frame::Query).map_err(|e| format!("{server}: {e}"))?;
    match bennu_wire::read_frame(&mut s).map_err(|e| format!("{server}: {e}"))? {
        Some(Frame::Records(r)) => {
            println!("ok {server}: {} records", r.len());
            Ok(())
        }
        other => Err(format!("{server}: expected RECORDS, got {other:?}")),
    }
}

fn cmd_qemu_smoke() -> Result<(), String> {
    let bin = crate::vm::qemu_bin()?;
    print!("{}", crate::vm::qemu_identity(&bin)?);
    let cmdline = crate::vm::smoke(&bin)?;
    print!("ok: KVM enabled, no block devices: {cmdline}");
    Ok(())
}

/// Counted emitter for the gate scenarios: `count` UDP datagrams
/// "<tag> <i>" back to back, each payload padded with '.' to `bytes`.
fn cmd_emit(args: &[String]) -> Result<(), String> {
    let o = options(args, &["from", "to", "tag", "count", "bytes"])?;
    let from: std::net::IpAddr = required(&o, "from")?
        .parse()
        .map_err(|e| format!("--from: {e}"))?;
    let to = addr(&required(&o, "to")?)?;
    let tag = required(&o, "tag")?;
    let num = |k: &str, d: u64| -> Result<u64, String> {
        o.get(k)
            .map_or(Ok(d), |s| s.parse().map_err(|e| format!("--{k}: {e}")))
    };
    let (count, bytes) = (num("count", 0)?, num("bytes", 64)?);
    let sock = UdpSocket::bind((from, 0)).map_err(|e| format!("bind {from}: {e}"))?;
    for i in 1..=count {
        let mut p = format!("{tag} {i}").into_bytes();
        let want = usize::try_from(bytes).map_err(|e| e.to_string())?;
        if p.len() > want {
            return Err(format!("--bytes {bytes} too small for '{tag} {i}'"));
        }
        p.resize(want, b'.');
        sock.send_to(&p, to)
            .map_err(|e| format!("send {tag} {i} to {to}: {e}"))?;
    }
    Ok(())
}

/// PoC-A supervisor (see `supervisor.rs`).
/// A bad command line is the outer error; how the supervisor ended, the inner.
fn cmd_supervise(args: &[String]) -> Result<Result<(), End>, String> {
    let o = options(
        args,
        &[
            "vm-dir",
            "gate-log",
            "standby",
            "period-ms",
            "file",
            "log",
            "plant",
            "ram",
            "epochs",
            "reference",
            "capture",
            "policy",
            "min-gap-ms",
            "background-ms",
            "gate",
            "victim",
            "keep-dev",
            "keep-ram",
            "crash-point",
            "heartbeat",
            "heartbeat-ms",
            "witness-heartbeat",
            "term",
            "node",
            "unprotected-after",
            "reprotect-ms",
            "fuse",
            "frames",
            "waterlevel",
            "pages",
            "inflight",
            "preship",
            "live-seed",
            "seed-base",
            "status",
            "check",
            "start",
            "logs",
            "uplink",
        ],
    )?;
    crate::evlog::set_policy(o.get("logs").map_or("complete", String::as_str))?;
    let ms = |k: &str| -> Result<Option<Duration>, String> {
        o.get(k)
            .map(|s| {
                s.parse()
                    .map(Duration::from_millis)
                    .map_err(|e| format!("--{k} {s}: {e}"))
            })
            .transpose()
    };
    let policy = crate::policy::parse(
        o.get("policy")
            .map_or(crate::policy::DEFAULT, String::as_str),
        ms("period-ms")?,
        ms("min-gap-ms")?,
        ms("background-ms")?,
    )?;
    let gate = match o.get("gate") {
        Some(g) => crate::supervisor::GateKind::parse(g)?,
        None => crate::supervisor::default_gate(o.get("capture").map(String::as_str)),
    };
    let plant = match plant_opt(&o) {
        None => crate::supervisor::Plant::None,
        Some("early-release") => crate::supervisor::Plant::EarlyRelease,
        Some("drop-page") => crate::supervisor::Plant::DropPage,
        Some("stall-mid-ship") => crate::supervisor::Plant::StallMidShip,
        Some("clear-dirty-bit") => crate::supervisor::Plant::ClearDirtyBit,
        Some("blind-trigger") => crate::supervisor::Plant::BlindTrigger,
        Some("fail-after-clear") => crate::supervisor::Plant::FailAfterClear,
        Some("dev-field") => crate::supervisor::Plant::DevField,
        Some("reship-rom-byte") => crate::supervisor::Plant::ReshipRomByte,
        Some("release-ahead") => crate::supervisor::Plant::ReleaseAhead,
        Some("dev-delta-base") => crate::supervisor::Plant::DevDeltaBase,
        Some("fail-fused") => crate::supervisor::Plant::FailFused,
        Some("xor-base") => crate::supervisor::Plant::XorBase,
        Some("release-next") => crate::supervisor::Plant::ReleaseNext,
        Some("drop-vq") => crate::supervisor::Plant::DropVq,
        Some("skip-seed-pass") => crate::supervisor::Plant::SkipSeedPass,
        Some("release-on-send") => crate::supervisor::Plant::ReleaseOnSend,
        Some("late-hold") => crate::supervisor::Plant::LateHold,
        Some("no-restart") => crate::supervisor::Plant::NoRestart,
        Some("stale-hello") => crate::supervisor::Plant::StaleHello,
        Some("exit-on-stream-error") => crate::supervisor::Plant::ExitOnStreamError,
        Some("release-on-any-ack") => crate::supervisor::Plant::ReleaseOnAnyAck,
        Some("open-without-grant") => crate::supervisor::Plant::OpenWithoutGrant,
        Some("false-qemu-gone") => crate::supervisor::Plant::FalseQemuGone,
        Some("false-uplink-down") => crate::supervisor::Plant::FalseUplinkDown,
        Some("same-epoch-switch") => crate::supervisor::Plant::SameEpochSwitch,
        Some(p) => {
            return Err(format!(
                "--plant {p}: known: early-release, drop-page, stall-mid-ship, clear-dirty-bit, \
                 blind-trigger, fail-after-clear, dev-field, reship-rom-byte, release-ahead, dev-delta-base, \
                 fail-fused, xor-base, release-next, drop-vq, skip-seed-pass, release-on-send, \
                 late-hold, no-restart, stale-hello, exit-on-stream-error, release-on-any-ack, \
                 open-without-grant, false-qemu-gone, false-uplink-down, same-epoch-switch"
            ));
        }
    };
    let ram = o.get("ram").map(|r| absolute(r)).transpose()?;
    let capture = capture(o.get("capture").map(String::as_str), ram)?;
    let epochs = o
        .get("epochs")
        .map(|s| s.parse().map_err(|e| format!("--epochs {s}: {e}")))
        .transpose()?;
    let check = match o.get("check").map(String::as_str) {
        None | Some("no") => false,
        Some("yes") => true,
        Some(v) => return Err(format!("--check {v}: want yes or no")),
    };
    let cfg = crate::supervisor::Config {
        vm_dir: absolute(&required(&o, "vm-dir")?)?,
        gate_log: absolute(&required(&o, "gate-log")?)?,
        standby: addr(&required(&o, "standby")?)?,
        policy,
        gate,
        file: absolute(&required(&o, "file")?)?,
        log: absolute(&required(&o, "log")?)?,
        plant,
        capture,
        epochs,
        reference: o.get("reference").map(|r| absolute(r)).transpose()?,
        victim: o
            .get("victim")
            .map(|s| crate::supervisor::parse_gpa(s))
            .transpose()?,
        keep_dev: o.get("keep-dev").map(|d| absolute(d)).transpose()?,
        keep_ram: o.get("keep-ram").map(|d| absolute(d)).transpose()?,
        crash_point: crash_point(&o)?,
        heartbeat: match (o.get("heartbeat"), ms("heartbeat-ms")?) {
            (None, None) => None,
            (Some(a), Some(p)) if !p.is_zero() => Some((addr(a)?, p)),
            _ => return Err("--heartbeat ADDR and --heartbeat-ms N (N > 0) go together".into()),
        },
        witness_heartbeat: match (o.get("witness-heartbeat"), o.get("heartbeat")) {
            (None, _) => None,
            (Some(w), Some(_)) => Some(addr(w)?),
            (Some(_), None) => return Err("--witness-heartbeat needs --heartbeat".into()),
        },
        serving: match (o.get("term"), o.get("node"), o.get("witness-heartbeat")) {
            (None, None, _) => None,
            (Some(t), Some(n), Some(w)) => Some(crate::supervisor::Serving {
                witness: addr(w)?,
                term: t.parse().map_err(|e| format!("--term {t}: {e}"))?,
                node: bennu_harness::text::parse_name(n)?,
            }),
            _ => return Err("--term and --node go together, with --witness-heartbeat".into()),
        },
        unprotected_after: match (
            o.get("unprotected-after").map(String::as_str),
            o.get("term"),
        ) {
            (Some("never"), _) | (None, None) => None,
            (None, Some(_)) => Some(crate::supervisor::UNPROTECTED_AFTER),
            (Some(ms), Some(_)) => {
                Some(Duration::from_millis(ms.parse().map_err(|e| {
                    format!("--unprotected-after {ms}: {e} (want ms or never)")
                })?))
            }
            (Some(_), None) => {
                return Err("--unprotected-after needs --term (the witness grants it)".into());
            }
        },
        reprotect: match (o.get("reprotect-ms").map(String::as_str), o.get("term")) {
            (Some("never"), _) | (None, None) => None,
            (None, Some(_)) => Some(crate::supervisor::REPROTECT_RETRY),
            (Some(ms), Some(_)) => {
                Some(Duration::from_millis(ms.parse().map_err(|e| {
                    format!("--reprotect-ms {ms}: {e} (want ms or never)")
                })?))
            }
            (Some(_), None) => {
                return Err("--reprotect-ms needs --term (the witness grants it)".into());
            }
        },
        fuse: match o.get("fuse").map(String::as_str) {
            None | Some("yes") => true,
            Some("no") => false,
            Some(v) => return Err(format!("--fuse {v}: want yes or no")),
        },
        waterlevel: match o.get("waterlevel").map(String::as_str) {
            None | Some("no") => false,
            Some("yes") => true,
            Some(v) => return Err(format!("--waterlevel {v}: want yes or no")),
        },
        frames: match o.get("frames").map(String::as_str) {
            None | Some("no") => false,
            Some("yes") => true,
            Some(v) => return Err(format!("--frames {v}: want yes or no")),
        },
        pages: o
            .get("pages")
            .map_or(Ok(Default::default()), |s| crate::delta::Encoding::parse(s))?,
        inflight: o.get("inflight").map_or(Ok(1), |s| {
            s.parse().map_err(|e| format!("--inflight {s}: {e}"))
        })?,
        preship: o
            .get("preship")
            .map(|s| {
                let bad = || format!("--preship {s}: want R,K (round period ms, clean rounds)");
                let (r, k) = s.split_once(',').ok_or_else(bad)?;
                Ok::<_, String>((
                    Duration::from_millis(r.parse().map_err(|_| bad())?),
                    k.parse().map_err(|_| bad())?,
                ))
            })
            .transpose()?,
        live_seed: o.get("live-seed").map_or(Ok(0), |s| {
            s.parse().map_err(|e| format!("--live-seed {s}: {e}"))
        })?,
        seed_base: o.get("seed-base").map(|p| absolute(p)).transpose()?,
        status: o.get("status").map(|p| absolute(p)).transpose()?,
        start_sole: match o.get("start").map(String::as_str) {
            None | Some("standby") => false,
            Some("sole") => true,
            Some(v) => return Err(format!("--start {v}: want standby or sole")),
        },
        uplink: match (o.get("uplink"), o.get("heartbeat")) {
            (None, _) => None,
            (Some(i), Some(_)) => Some(i.clone()),
            (Some(_), None) => return Err("--uplink needs --heartbeat".into()),
        },
    };
    if check {
        // The node agent's start: refuse what `run` would refuse, touch nothing.
        return Ok(crate::supervisor::check_config(&cfg).map_err(End::from));
    }
    Ok(crate::supervisor::run(&cfg))
}

/// PoC-A receiver (see `receiver.rs`).
/// A bad command line is the outer error; how the receiver ended, the inner.
fn cmd_receive(args: &[String]) -> Result<Result<(), End>, String> {
    let o = options(
        args,
        &[
            "listen",
            "dir",
            "log",
            "ram",
            "plant",
            "crash-point",
            "heartbeat",
            "heartbeat-timeout-ms",
            "vm-dir",
            "witness",
            "term",
            "node",
            "journal",
            "inflight",
            "archive",
            "probe",
            "resave",
            "keep-generation",
            "track",
            "logs",
            "uplink",
        ],
    )?;
    crate::evlog::set_policy(o.get("logs").map_or("complete", String::as_str))?;
    let witness = match (o.get("witness"), o.get("term"), o.get("node")) {
        (None, None, None) => None,
        (Some(a), Some(t), Some(n)) => {
            let at = addr(a)?;
            let term = match t.as_str() {
                // TASK-0138/0143: a node that comes up as standby takes the
                // current term, which its primary's hello must carry.
                "lease" => {
                    let l = crate::witness::lease_within(at, Duration::from_secs(10))?;
                    eprintln!(
                        "{} receive: term {} from the witness's lease (holder {})",
                        prog(),
                        l.term,
                        l.holder
                    );
                    l.term
                }
                t => t
                    .parse()
                    .map_err(|e| format!("--term {t}: {e} (want a term or lease)"))?,
            };
            let uplink = o.get("uplink").cloned();
            if let Some(i) = &uplink {
                // Fail at the start, not at the claim.
                crate::uplink::carrier(i)?;
            }
            Some(crate::receiver::Witness {
                addr: at,
                term,
                node: n.clone(),
                uplink,
            })
        }
        _ => return Err("--witness, --term and --node go together".into()),
    };
    if witness.is_none() && o.contains_key("uplink") {
        return Err("--uplink needs --witness".into());
    }
    let (listen, dir, log) = (
        addr(&required(&o, "listen")?)?,
        absolute(&required(&o, "dir")?)?,
        absolute(&required(&o, "log")?)?,
    );
    let (plant, promote_first, early_reemit) = match plant_opt(&o) {
        None | Some("preship-apply-early") | Some("adopt-term") => (false, false, false),
        Some("ack-before-publication") => (true, false, false),
        Some("promote-before-grant") => (false, true, false),
        Some("early-reemit") => (false, false, true),
        Some(p) => {
            return Err(format!(
                "--plant {p}: known: ack-before-publication, promote-before-grant, adopt-term, \
                 early-reemit, preship-apply-early"
            ));
        }
    };
    let apply_early = plant_opt(&o).is_some_and(|p| p == "preship-apply-early");
    let journal = match o.get("journal").map(String::as_str) {
        None | Some("no") => false,
        Some("yes") => true,
        Some(v) => return Err(format!("--journal {v}: want yes or no")),
    };
    let inflight: u64 = o.get("inflight").map_or(Ok(1), |s| {
        s.parse().map_err(|e| format!("--inflight {s}: {e}"))
    })?;
    if inflight == 0 || (inflight > 1 && !journal) {
        return Err(
            "--inflight K (K >= 1) sets the journal's replay bound: give --journal yes".into(),
        );
    }
    let hook = crash_point(&o)?;
    if plant && hook.is_some() {
        return Err("--plant and --crash-point are both armed through stdin: give one".into());
    }
    let detect = match (
        o.get("heartbeat"),
        o.get("heartbeat-timeout-ms"),
        o.get("vm-dir"),
    ) {
        (None, None, None) if promote_first || journal || early_reemit => {
            // Not naming the plants: a shipping build has none to name.
            return Err("--journal and the detector's plants need --heartbeat".into());
        }
        (None, None, None) => None,
        (Some(a), Some(ms), Some(vm)) => {
            // No promotion on a detection alone (TASK-0092): a false one
            // would be a second server.
            let witness = witness.ok_or("--heartbeat needs --witness, --term and --node")?;
            let a = addr(a)?;
            Some(crate::receiver::Detect {
                sock: std::net::UdpSocket::bind(a).map_err(|e| format!("bind {a}: {e}"))?,
                timeout: Duration::from_millis(
                    ms.parse()
                        .map_err(|e| format!("--heartbeat-timeout-ms {ms}: {e}"))?,
                ),
                vm_dir: absolute(vm)?,
                plant_promote_first: promote_first,
                plant_adopt_term: plant_opt(&o).is_some_and(|p| p == "adopt-term"),
                witness,
                journal,
                plant_early_reemit: early_reemit,
                inflight,
                exit: exit_with,
                probe: o
                    .get("probe")
                    .map(|a| {
                        a.parse::<std::net::Ipv4Addr>()
                            .map_err(|e| format!("--probe {a}: {e}"))
                            .and_then(crate::probe::Probe::open)
                    })
                    .transpose()?,
                resave: match o.get("resave").map(String::as_str) {
                    None | Some("no") => false,
                    Some("yes") => true,
                    Some(v) => return Err(format!("--resave {v}: want yes or no")),
                },
                keep_generation: o.get("keep-generation").map(|p| absolute(p)).transpose()?,
                track: match o.get("track").map(String::as_str) {
                    None | Some("no") => false,
                    Some("yes") => true,
                    Some(v) => return Err(format!("--track {v}: want yes or no")),
                },
            })
        }
        _ => return Err("--heartbeat, --heartbeat-timeout-ms and --vm-dir go together".into()),
    };
    if detect.is_none()
        && ["witness", "probe", "resave", "keep-generation", "track"]
            .iter()
            .any(|k| o.contains_key(*k))
    {
        return Err(
            "--witness, --probe, --resave, --keep-generation and --track need \
                    --heartbeat: only the detector uses them"
                .into(),
        );
    }
    match o.get("ram") {
        None if plant
            || apply_early
            || hook.is_some()
            || detect.is_some()
            || o.contains_key("archive") =>
        {
            Err("--plant, --crash-point, --heartbeat and --archive need --ram".into())
        }
        None => Ok(crate::receiver::run(listen, &dir, &log).map_err(End::from)),
        Some(r) => Ok(crate::receiver::run_delta(
            listen,
            &dir,
            &absolute(r)?,
            &log,
            plant,
            hook,
            detect,
            apply_early,
            o.get("archive")
                .map(|a| absolute(a))
                .transpose()?
                .as_deref(),
        )),
    }
}

/// The witness (see `witness.rs`).
fn cmd_witness(args: &[String]) -> Result<(), String> {
    let o = options(
        args,
        &[
            "listen",
            "state",
            "log",
            "fence-agent",
            "init-holder",
            "fence-timeout-ms",
            "holder-timeout-ms",
            "plant",
        ],
    )?;
    let fence_timeout = match o.get("fence-timeout-ms") {
        None => crate::witness::FENCE_TIMEOUT,
        Some(ms) => Duration::from_millis(
            ms.parse()
                .map_err(|e| format!("--fence-timeout-ms {ms}: {e}"))?,
        ),
    };
    let holder_timeout = match o.get("holder-timeout-ms") {
        None => crate::witness::HOLDER_TIMEOUT,
        Some(ms) => Duration::from_millis(
            ms.parse()
                .map_err(|e| format!("--holder-timeout-ms {ms}: {e}"))?,
        ),
    };
    let plant = plant_opt(&o);
    if let Some(p) = plant.filter(|p| !["grant-before-fence", "grant-on-claim"].contains(p)) {
        return Err(format!(
            "--plant {p}: known: grant-before-fence, grant-on-claim"
        ));
    }
    crate::witness::run(&crate::witness::Config {
        listen: addr(&required(&o, "listen")?)?,
        state: absolute(&required(&o, "state")?)?,
        log: absolute(&required(&o, "log")?)?,
        fence_agent: addr(&required(&o, "fence-agent")?)?,
        init_holder: required(&o, "init-holder")?,
        fence_timeout,
        plant_grant_before_fence: plant == Some("grant-before-fence"),
        holder_timeout,
        plant_grant_on_claim: plant == Some("grant-on-claim"),
    })
}

/// The fence agent (see `witness.rs`).
fn cmd_fence_agent(args: &[String]) -> Result<(), String> {
    let o = options(args, &["listen", "plant"])?;
    let no_cut = match plant_opt(&o) {
        None => false,
        Some("no-cut") => true,
        Some(p) => return Err(format!("--plant {p}: known: no-cut")),
    };
    crate::witness::run_fence_agent(addr(&required(&o, "listen")?)?, no_cut)
}

/// Oracle, RAM (see `oracle.rs`): prints the report; exit 1 on a difference.
fn cmd_ram_diff(args: &[String]) -> Result<(), String> {
    let [a, b, rest @ ..] = args else {
        return Err("ram-diff A B [--limit N]".into());
    };
    let o = options(rest, &["limit"])?;
    let limit = o.get("limit").map_or(Ok(20), |s| {
        s.parse().map_err(|e| format!("--limit {s}: {e}"))
    })?;
    let read = |p: &String| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    let d = crate::oracle::ram_diff(&read(a)?, &read(b)?)?;
    print!("{}", crate::oracle::render_ram(&d, limit));
    if d.is_empty() {
        Ok(())
    } else {
        Err(format!("{} pages differ", d.len()))
    }
}

/// Oracle, device state (see `oracle.rs`); exit 1 on a difference.
fn cmd_dev_diff(args: &[String]) -> Result<(), String> {
    let [a, b] = args else {
        return Err("dev-diff A B".into());
    };
    let state = |p: &String| crate::oracle::dev_state(Path::new(p));
    let d = crate::oracle::dev_diff(&state(a)?, &state(b)?)?;
    print!("{}", crate::oracle::render_dev(&d));
    if d.is_empty() {
        Ok(())
    } else {
        Err(format!("{} device fields differ", d.len()))
    }
}

/// PoC-A measurements over run directories (see `poc_report.rs`).
fn cmd_poc_report(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("poc-report: give one or more run directories".into());
    }
    let dirs: Vec<&Path> = args.iter().map(Path::new).collect();
    print!("{}", crate::poc_report::report(&dirs)?);
    Ok(())
}

/// PoC-D cut-policy table (see `poc_report::policy_report`).
fn cmd_policy_report(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("policy-report: give one or more measure- run directories".into());
    }
    let dirs: Vec<&Path> = args.iter().map(Path::new).collect();
    print!("{}", crate::poc_report::policy_report(&dirs)?);
    Ok(())
}

/// First reply after a silence (see `poc_report::silence_report`).
fn cmd_silence_report(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("silence-report: give one or more silence- run directories".into());
    }
    let dirs: Vec<&Path> = args.iter().map(Path::new).collect();
    print!("{}", crate::poc_report::silence_report(&dirs)?);
    Ok(())
}

/// `--capture` (default: delta with `--ram`, else full); every mode but
/// full needs `--ram`.
fn capture(mode: Option<&str>, ram: Option<PathBuf>) -> Result<crate::supervisor::Capture, String> {
    use crate::supervisor::Capture;
    match (mode, ram) {
        (None | Some("full"), None) => Ok(Capture::Full),
        (None | Some("delta"), Some(ram)) => Ok(Capture::Delta { ram }),
        (Some("cut"), Some(ram)) => Ok(Capture::Cut {
            ram,
            cross_check: false,
        }),
        (Some("cut-checked"), Some(ram)) => Ok(Capture::Cut {
            ram,
            cross_check: true,
        }),
        (Some(m @ ("full" | "delta" | "cut" | "cut-checked")), _) => {
            Err(format!("--capture {m}: needs --ram exactly when not full"))
        }
        (Some(m), _) => Err(format!(
            "--capture {m}: known: full, delta, cut, cut-checked"
        )),
    }
}

/// Candidate comparison table (see `poc_report::eval_report`).
fn cmd_eval_report(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("eval-report: give one or more eval- run directories".into());
    }
    let dirs: Vec<&Path> = args.iter().map(Path::new).collect();
    print!("{}", crate::poc_report::eval_report(&dirs)?);
    Ok(())
}

/// Per-frame hold split (see `hold_split.rs`).
fn cmd_hold_split(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("hold-split: give one or more eval- run directories".into());
    }
    let dirs: Vec<&Path> = args.iter().map(Path::new).collect();
    print!("{}", crate::hold_split::report(&dirs)?);
    Ok(())
}

/// The seed's pinger (`pinger.rs`), in the client's namespace.
fn cmd_pinger(args: &[String]) -> Result<(), String> {
    let o = options(args, &["to", "interval-ms", "log"])?;
    let to = required(&o, "to")?;
    let ms: u64 = o.get("interval-ms").map_or(Ok(10), |s| {
        s.parse().map_err(|e| format!("--interval-ms: {e}"))
    })?;
    crate::pinger::run(
        to.parse().map_err(|e| format!("--to {to}: {e}"))?,
        Duration::from_millis(ms),
        Path::new(&required(&o, "log")?),
    )
}
/// One claim to the witness (see `fence.rs`).
fn cmd_claim(args: &[String]) -> Result<(), String> {
    let o = options(args, &["witness", "term", "node", "uplink"])?;
    let t = required(&o, "term")?;
    let uplink = match o.get("uplink").map(String::as_str) {
        None => None,
        Some("up") => Some(true),
        Some("down") => Some(false),
        Some(v) => return Err(format!("--uplink {v}: want up or down")),
    };
    crate::fence::claim_cli(
        addr(&required(&o, "witness")?)?,
        t.parse().map_err(|e| format!("--term {t}: {e}"))?,
        &required(&o, "node")?,
        uplink,
    )
}

/// Network weather impact table (see `weather::table`) over `weather-*`
/// run directories: each run's `verdict`, and `measure` with the
/// supervisor and gate logs (ride-out) or `fence-timing` (failover).
fn cmd_weather_report(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("weather-report: give one or more weather-* run directories".into());
    }
    let mut runs = Vec::new();
    let mut water = Vec::new();
    for a in args {
        let d = Path::new(a);
        let read = |f: &str| std::fs::read_to_string(d.join(f));
        let need = |f: &str| read(f).map_err(|e| format!("{}/{f}: {e}", d.display()));
        need("weather")?;
        // A run directory is named <scenario>-<tag>: drop the tag.
        let name = d
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.rsplit_once('-'))
            .map(|(s, _)| s.to_string())
            .ok_or_else(|| format!("{}: not <scenario>-<tag>", d.display()))?;
        let window = match read("measure") {
            Ok(m) => Some(crate::poc_report::policy_run(
                &m,
                &need("supervisor.log")?,
                &need("gate.log")?,
                &need("frames")?,
                None,
            )?),
            Err(_) => None,
        };
        // TASK-0148: runs recorded before queue.log existed have none.
        if let Ok(q) = read("queue.log") {
            let w = crate::waterlevel::water(
                &q,
                &need("supervisor.log")?,
                &need("gate.log")?,
                &need("frames")?,
            )?;
            let run = d
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned());
            water.push((run, crate::weather::verdict_codes(&need("verdict")?), w));
        }
        let timing = read("fence-timing").unwrap_or_default();
        runs.push(crate::weather::Run {
            scenario: name,
            verdict: crate::weather::verdict_codes(&need("verdict")?),
            window,
            to_promoted_ms: crate::weather::timing_ms(&timing, "fault-to-promoted-rarp-ms"),
            to_reply_ms: crate::weather::timing_ms(&timing, "fault-to-next-reply-ms"),
            steps: crate::weather::applied(&read("rig.log").unwrap_or_default()),
        });
    }
    print!("{}", crate::weather::table(&runs));
    let steps = crate::weather::steps_table(&runs);
    if !steps.is_empty() {
        print!("\n{steps}");
    }
    if !water.is_empty() {
        print!("\n{}", crate::waterlevel::table(&water));
    }
    Ok(())
}

/// The node agent (see `node.rs`).
/// `status --config FILE | --file STATUS` ([`crate::status`]).
fn cmd_status(args: &[String]) -> Result<(), End> {
    let o = options(args, &["config", "file"])?;
    let path = match (o.get("config"), o.get("file")) {
        (Some(c), None) => {
            let text = std::fs::read_to_string(c).map_err(|e| format!("{c}: {e}"))?;
            crate::node::parse(&text)?.status
        }
        (None, Some(f)) => PathBuf::from(f),
        _ => {
            return Err(End::from(
                "give one of --config FILE and --file STATUS".to_string(),
            ));
        }
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (out, healthy) = crate::status::render(&text, bennu_harness::text::now_ns())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    print!("{out}");
    if healthy {
        Ok(())
    } else {
        Err(End::from(format!("{}: not healthy", path.display())))
    }
}

fn cmd_node(args: &[String]) -> Result<(), String> {
    let o = options(args, &["config"])?;
    let path = absolute(&required(&o, "config")?)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cfg = crate::node::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::node::run(&cfg, &path)
}
