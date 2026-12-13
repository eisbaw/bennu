//! Output gate scenarios (TASK-0023 spike): sch_plug on the primary's
//! uplink, judged by the gate oracle (`bennu-harness gate-check`).
//!
//! - `gate-kernel`: a stand-in guest sends counted UDP datagrams and ARP;
//!   checks what sch_plug holds and releases (ARP and IPv4), what a second
//!   block before release does, and that the driver fails on a drop at
//!   the limit. Facts the driver relies on, asserted so a kernel change
//!   shows up.
//! - `gate`: the reference guest under KVM, the reference client, and the
//!   supervisor protocol per epoch: QMP stop, block, cont, ack over the
//!   replication link, release. The oracle must pass it; also measures
//!   hold, release latency and throughput (`gate-metrics`).
//! - `gate-early-release`: the same with a planted bug, release before
//!   the ack. The oracle must flag it naming the frame and epoch.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::gate::{self as oracle, Frames, GateLog, Mark};
use bennu_harness::text::{self, now_ns};

use crate::gate::{self, Stats};
use crate::pcap;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{ensure, fresh_nonce, harness, say};
use crate::topology::{self as topo, CLIENT, CLIENT_IP, GUEST_IP, GUEST_MAC, GUEST_PORT, PRIMARY};

const UPLINK: &str = "up";
/// The primary's uplink as the switch capture names it.
const SWITCH_LINK: &str = "primary-up";
/// Long enough for frames to cross a veth and the bridge into the qdisc.
const SETTLE: Duration = Duration::from_millis(50);
/// How long the kernel scenario holds an epoch before releasing it.
const HOLD: Duration = Duration::from_millis(100);
const ETHERTYPE_ARP: u16 = 0x0806;

// ---- gate-kernel --------------------------------------------------------

fn tc(rig: &mut Rig, argv: &[String]) -> Result<()> {
    rig.run(
        PRIMARY,
        &argv.iter().map(String::as_str).collect::<Vec<_>>(),
    )
    .map(drop)
}

fn plug_op(rig: &mut Rig, op: &str) -> Result<u64> {
    let t = now_ns();
    tc(rig, &gate::change_argv(UPLINK, op))?;
    Ok(t)
}

fn stats(rig: &mut Rig) -> Result<Stats> {
    let out = rig.run(
        PRIMARY,
        &gate::stats_argv(UPLINK)
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    )?;
    gate::parse_stats(&out)
}

/// Record a mismatch in `problems` rather than failing at once: the run
/// goes on so its captures are stopped and can explain the mismatch.
fn expect_stats(
    rig: &mut Rig,
    problems: &mut Vec<String>,
    (sent, backlog): (u64, u64),
    ctx: &str,
) -> Result<()> {
    let s = stats(rig)?;
    if s.sent_pkts != sent || s.backlog_pkts != backlog || s.dropped != 0 {
        problems.push(format!(
            "{ctx}: want sent {sent} backlog {backlog} dropped 0, got {s:?}"
        ));
    }
    Ok(())
}

/// `count` UDP datagrams "<tag> <i>" from the stand-in guest to the
/// client, each padded to `bytes` of payload.
fn emit(rig: &mut Rig, tag: &str, count: u64, bytes: u64) -> Result<()> {
    let exe = rig.exe().to_string_lossy().into_owned();
    let (to, from) = (
        format!("{CLIENT_IP}:{}", topo::CHATTER_PORT),
        GUEST_IP.to_string(),
    );
    let (n, b) = (count.to_string(), bytes.to_string());
    rig.run(
        "guest-primary",
        &[
            &exe, "emit", "--from", &from, "--to", &to, "--tag", tag, "--count", &n, "--bytes", &b,
        ],
    )
    .map(drop)
}

fn mac_of(rig: &mut Rig, ns: &str, dev: &str) -> Result<String> {
    let s = rig.run(ns, &["ip", "-o", "link", "show", "dev", dev])?;
    s.split_whitespace()
        .skip_while(|w| *w != "link/ether")
        .nth(1)
        .map(str::to_string)
        .ok_or_else(|| format!("{ns}: no MAC for {dev}: {s}"))
}

/// A guest frame as the kernel scenario names it: the tag of a datagram
/// `emit` sent ("a 3"), "arp", or else its description, so a frame
/// nobody sent on purpose shows up in the lists.
fn label(f: &pcap::Frame) -> Option<String> {
    let h = pcap::headers(&f.data)?;
    if h.src_mac != GUEST_MAC {
        return None;
    }
    if h.ethertype == ETHERTYPE_ARP {
        return Some("arp".into());
    }
    match h.udp_payload {
        Some(p) if h.ipv4.is_some_and(|(_, d)| d == CLIENT_IP) => Some(
            String::from_utf8_lossy(&p)
                .trim_end_matches('.')
                .to_string(),
        ),
        _ => Some(format!("{} ({} B)", describe(&f.data), f.data.len())),
    }
}

/// Guest frames at the switch within `(from, to]`, as labels.
fn at_switch(frames: &[pcap::Frame], from: u64, to: u64) -> Vec<String> {
    frames
        .iter()
        .filter(|f| f.t > from && f.t <= to)
        .filter_map(label)
        .collect()
}

fn labels(tag: &str, range: std::ops::RangeInclusive<u64>) -> Vec<String> {
    range.map(|i| format!("{tag} {i}")).collect()
}

pub fn kernel(out: &Path) -> Result<()> {
    let mut rig = Rig::build(out)?;
    let mut problems = Vec::new();
    rig.place_guest(PRIMARY, GUEST_IP, GUEST_MAC, false)?;
    // Static neighbours: no ARP of either side's kernel muddies the counts;
    // the only ARP frames are the ones sent on purpose.
    let client_mac = mac_of(&mut rig, CLIENT, UPLINK)?;
    let cip = CLIENT_IP.to_string();
    rig.run(
        "guest-primary",
        &[
            "ip",
            "neigh",
            "replace",
            &cip,
            "lladdr",
            &client_mac,
            "dev",
            "eth0",
            "nud",
            "permanent",
        ],
    )?;
    let (gip, gmac) = (GUEST_IP.to_string(), topo::fmt_mac(GUEST_MAC));
    rig.run(
        CLIENT,
        &[
            "ip",
            "neigh",
            "replace",
            &gip,
            "lladdr",
            &gmac,
            "dev",
            UPLINK,
            "nud",
            "permanent",
        ],
    )?;

    // A: what is queued before block leaves only on release; later frames
    // stay held. ARP and IPv4 alike.
    let a0 = now_ns();
    tc(&mut rig, &gate::install_argv(UPLINK, gate::LIMIT_BYTES))?;
    rig.announce(PRIMARY)?;
    emit(&mut rig, "a", 3, 64)?;
    thread::sleep(SETTLE);
    expect_stats(
        &mut rig,
        &mut problems,
        (0, 4),
        "A: fresh plug, ARP + 3 datagrams",
    )?;
    plug_op(&mut rig, "block")?;
    emit(&mut rig, "b", 2, 64)?;
    rig.announce(PRIMARY)?;
    thread::sleep(HOLD);
    expect_stats(
        &mut rig,
        &mut problems,
        (0, 7),
        "A: blocked, before release",
    )?;
    let rel1 = plug_op(&mut rig, "release")?;
    thread::sleep(SETTLE);
    expect_stats(
        &mut rig,
        &mut problems,
        (4, 3),
        "A: after the first release",
    )?;
    plug_op(&mut rig, "block")?;
    let rel2 = plug_op(&mut rig, "release")?;
    thread::sleep(SETTLE);
    expect_stats(
        &mut rig,
        &mut problems,
        (7, 0),
        "A: after the second release",
    )?;
    tc(
        &mut rig,
        &["tc", "qdisc", "del", "dev", UPLINK, "root"].map(String::from),
    )?;
    let a1 = now_ns();

    // C: a second block before release.
    tc(&mut rig, &gate::install_argv(UPLINK, gate::LIMIT_BYTES))?;
    emit(&mut rig, "p", 5, 64)?;
    thread::sleep(SETTLE);
    plug_op(&mut rig, "block")?;
    emit(&mut rig, "q", 3, 64)?;
    thread::sleep(SETTLE);
    plug_op(&mut rig, "block")?;
    let c_rel = plug_op(&mut rig, "release")?;
    thread::sleep(SETTLE);
    let after_second = stats(&mut rig)?;
    let c_open = plug_op(&mut rig, "release_indefinite")?;
    thread::sleep(SETTLE);
    expect_stats(
        &mut rig,
        &mut problems,
        (8, 0),
        "C: after release_indefinite",
    )?;
    tc(
        &mut rig,
        &["tc", "qdisc", "del", "dev", UPLINK, "root"].map(String::from),
    )?;
    let c1 = now_ns();

    // B: the limit, through the driver: over-limit frames are dropped and
    // the driver's release fails naming the drop.
    const SMALL_LIMIT: u64 = 4000;
    const BIG: u64 = 1000;
    rig.gate_install(PRIMARY, SMALL_LIMIT)?;
    emit(&mut rig, "c", 10, BIG)?;
    thread::sleep(SETTLE);
    let at_limit = rig.gate_stats()?;
    let e = rig.gate_block()?;
    let b_rel = now_ns();
    let release = rig.gate_release(e);
    thread::sleep(SETTLE);
    rig.stop_captures()?;
    let sw = rig.captured(SWITCH_LINK)?.to_vec();
    if !problems.is_empty() {
        let frames: Vec<String> = sw
            .iter()
            .filter_map(|f| label(f).map(|l| format!("  {} {l}", f.t)))
            .collect();
        return Err(format!(
            "{}\nguest frames at the switch (install A {a0}, release 1 {rel1}, release 2 {rel2}, end A {a1}):\n{}",
            problems.join("\n"),
            frames.join("\n")
        ));
    }

    // Judged by the switch capture.
    let mut want_a: Vec<String> = vec!["arp".into()];
    want_a.extend(labels("a", 1..=3));
    let mut want_b = labels("b", 1..=2);
    want_b.push("arp".into());
    let got = (
        at_switch(&sw, a0, rel1),
        at_switch(&sw, rel1, rel2),
        at_switch(&sw, rel2, a1),
    );
    ensure(
        got.0.is_empty() && got.1 == want_a && got.2 == want_b,
        || {
            format!(
                "A: frames at the switch: before release {:?}, after release 1 {:?} (want {want_a:?}), after release 2 {:?} (want {want_b:?})",
                got.0, got.1, got.2
            )
        },
    )?;
    say(&format!(
        "gate-kernel: plug held ARP + IPv4 until release; release 1 let out {:?}, release 2 {:?}",
        got.1, got.2
    ));

    let second = at_switch(&sw, c_rel, c_open);
    let rest = at_switch(&sw, c_open, c1);
    say(&format!(
        "gate-kernel: second block before release: release let out {} packet(s) {second:?} (tc sent {}), backlog {}; release_indefinite let out {rest:?}",
        second.len(),
        after_second.sent_pkts,
        after_second.backlog_pkts
    ));
    // sch_plug keeps one closed-epoch count: the second block overwrites
    // the first epoch's 5 with the second's 3, and the release lets out 3
    // packets from the head, all of the first epoch.
    ensure(second == labels("p", 1..=3), || {
        format!(
            "C: second block then release let out {second:?}, want p 1..3 (boundary broken as sch_plug.c reads)"
        )
    })?;

    say(&format!(
        "gate-kernel: limit {SMALL_LIMIT} B, 10 datagrams of {BIG} B payload: queued {} ({} B), dropped {}",
        at_limit.backlog_pkts, at_limit.backlog_bytes, at_limit.dropped
    ));
    ensure(
        at_limit.dropped > 0
            && at_limit.backlog_bytes <= SMALL_LIMIT
            && at_limit.dropped + at_limit.backlog_pkts == 10,
        || format!("B: at the limit: {at_limit:?}"),
    )?;
    let err = release.err().unwrap_or_default();
    ensure(
        err.contains("dropped") && err.contains("output lost"),
        || format!("B: the driver's release did not fail on the drop: '{err}'"),
    )?;
    let released = at_switch(&sw, b_rel, u64::MAX);
    ensure(released.len() as u64 == at_limit.backlog_pkts, || {
        format!(
            "B: {} frames left, {} were queued: {released:?}",
            released.len(),
            at_limit.backlog_pkts
        )
    })?;
    say(&format!("gate-kernel: driver failed loudly: {err}"));
    Ok(())
}

// ---- gate, gate-early-release --------------------------------------------

/// Running window of the guest per epoch. The Xen paper (PRD) used ~25 ms epochs.
const EPOCH_RUN: Duration = Duration::from_millis(20);
const BASELINE_TXNS: u64 = 200;
const GATED_TXNS: u64 = 40;
/// Bounds a gated client that never finishes (one transaction per epoch).
const GATED_TIMEOUT: Duration = Duration::from_secs(30);
/// After opening the gate: time for the held frames to reach the switch.
const OPEN_SETTLE: Duration = Duration::from_millis(200);

/// What the oracle must say about a gate run: `acceptance/gate.expected`.
const GATE_EXPECTED: &str = include_str!("../../../acceptance/gate.expected");

/// The reason codes `scenario` must give, in order (empty for PASS).
fn expected_codes(scenario: &str) -> Result<(String, Vec<String>)> {
    let mut found = Vec::new();
    for l in GATE_EXPECTED
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let mut w = l.split(' ');
        let (Some(s), Some(v)) = (w.next(), w.next()) else {
            return Err(format!("acceptance/gate.expected: bad line '{l}'"));
        };
        let codes: Vec<String> = w.map(str::to_string).collect();
        for c in &codes {
            oracle::Code::parse(c)
                .ok_or_else(|| format!("acceptance/gate.expected: unknown code '{c}'"))?;
        }
        if s == scenario {
            found.push((v.to_string(), codes));
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        n => Err(format!(
            "acceptance/gate.expected: {n} lines for '{scenario}', want 1"
        )),
    }
}

/// One timed client run of `count` transactions back to back.
fn client_run(
    rig: &mut Rig,
    harness: &Path,
    log: &Path,
    count: u64,
) -> Result<std::process::Child> {
    let exe = harness.to_string_lossy().into_owned();
    let server = format!("{GUEST_IP}:{}", topo::GUEST_PORT_TCP);
    let nonce = text::fmt_nonce(fresh_nonce(harness)?);
    let (n, l) = (count.to_string(), log.to_string_lossy().into_owned());
    let stderr = log.with_extension("stderr");
    rig.spawn_logged(
        CLIENT,
        &[
            &exe,
            "client",
            "--server",
            &server,
            "--nonce",
            &nonce,
            "--count",
            &n,
            "--log",
            &l,
            "--interval-ms",
            "0",
        ],
        &stderr,
    )
}

/// Per-epoch command times of the supervisor, for the metrics.
#[derive(Default)]
struct Timings {
    block: Vec<Duration>,
    release: Vec<Duration>,
    ack: Vec<Duration>,
}

fn timed<T>(v: &mut Vec<Duration>, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let t0 = Instant::now();
    let r = f()?;
    v.push(t0.elapsed());
    Ok(r)
}

/// The standby holds the epoch: a stand-in for the checkpoint ACK, one
/// round trip over the replication link while the uplink is plugged.
fn ack(rig: &mut Rig) -> Result<()> {
    let standby = topo::addr(topo::STANDBY, topo::Segment::Repl)
        .expect("standby has a replication address")
        .to_string();
    rig.run(
        PRIMARY,
        &["ping", "-n", "-q", "-c", "1", "-W", "1", &standby],
    )
    .map(drop)
    .map_err(|e| format!("ack over the replication link failed while the uplink is plugged: {e}"))
}

/// One epoch of the supervisor. `last`: the guest stays stopped.
fn epoch(rig: &mut Rig, planted: bool, last: bool, tm: &mut Timings) -> Result<()> {
    thread::sleep(EPOCH_RUN);
    let e = rig.gate_filling()?;
    rig.qmp(PRIMARY, r#"{"execute": "stop"}"#)?;
    rig.gate_mark(Mark::Stop, e)?;
    let blocked = timed(&mut tm.block, || rig.gate_block())?;
    ensure(blocked == e, || {
        format!("gate closed epoch {blocked}, expected {e}")
    })?;
    if !last {
        rig.gate_mark(Mark::Cont, e)?;
        rig.qmp(PRIMARY, r#"{"execute": "cont"}"#)?;
    }
    if planted {
        // Planted bug: output released before the standby holds the epoch.
        timed(&mut tm.release, || rig.gate_release(e))?;
        timed(&mut tm.ack, || ack(rig))?;
        rig.gate_mark(Mark::Ack, e)?;
    } else {
        timed(&mut tm.ack, || ack(rig))?;
        rig.gate_mark(Mark::Ack, e)?;
        timed(&mut tm.release, || rig.gate_release(e))?;
    }
    Ok(())
}

/// Short description of a frame for `frames` and the oracle's findings.
fn describe(data: &[u8]) -> String {
    let Some(h) = pcap::headers(data) else {
        return "runt".into();
    };
    match (h.ethertype, h.ipv4, h.ip_proto) {
        (ETHERTYPE_ARP, _, _) => "arp".into(),
        (_, Some((s, d)), Some(p)) => {
            let proto = match p {
                1 => "icmp".to_string(),
                6 => "tcp".to_string(),
                17 => "udp".to_string(),
                n => format!("proto {n}"),
            };
            format!("ipv4 {proto} {s} > {d}")
        }
        (t, _, _) => format!("ethertype 0x{t:04x}"),
    }
}

fn to_frames(raw: &[pcap::Frame], since: u64) -> Vec<oracle::Frame> {
    raw.iter()
        .filter(|f| f.t >= since)
        .map(|f| oracle::Frame {
            t: f.t,
            id: oracle::frame_id(&f.data),
            desc: describe(&f.data),
        })
        .collect()
}

fn ms(d: u64) -> String {
    format!("{:.3}", d as f64 / 1e6)
}

/// p50, p99 and max of `v` (ns), as ms.
fn spread(mut v: Vec<u64>) -> String {
    if v.is_empty() {
        return "n/a".into();
    }
    v.sort_unstable();
    let at = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    format!(
        "p50 {} p99 {} max {} ms (n {})",
        ms(at(0.5)),
        ms(at(0.99)),
        ms(at(1.0)),
        v.len()
    )
}

fn durations(v: &[Duration]) -> String {
    spread(v.iter().map(|d| d.as_nanos() as u64).collect())
}

/// Hold, release latency, epoch cycle and the replication check, from the
/// run's own evidence.
fn metrics(log: &GateLog, frames: &Frames, tm: &Timings, repl_icmp: usize) -> Result<String> {
    let tl = oracle::timeline(log)?;
    let (paired, _) = oracle::pair(&tl, frames)?;
    let hold: Vec<u64> = paired
        .iter()
        .filter_map(|p| p.switch_t.map(|s| s - p.emit.t))
        .collect();
    let mut release_latency = Vec::new();
    let mut held_over_ack = 0;
    for (i, ep) in tl.epochs.iter().enumerate() {
        let e = i as u64 + 1;
        let arrivals: Vec<u64> = paired
            .iter()
            .filter(|p| p.epoch == e)
            .filter_map(|p| p.switch_t)
            .collect();
        if let (Some(r), Some(first)) = (ep.release, arrivals.iter().min()) {
            release_latency.push(first.saturating_sub(r));
        }
        if let Some(a) = ep.ack
            && paired
                .iter()
                .any(|p| p.emit.t < a && p.switch_t.is_some_and(|s| s > a))
        {
            held_over_ack += 1;
        }
    }
    let stops: Vec<u64> = tl.epochs.iter().filter_map(|e| e.stop).collect();
    let cycle: Vec<u64> = stops.windows(2).map(|w| w[1] - w[0]).collect();
    Ok(format!(
        "epochs {}\nepoch-cycle {}\nhold {}\nrelease-latency {}\nblock-cmd {}\nrelease-cmd {}\nack {}\nrepl-acks-while-frames-held {held_over_ack}\nrepl-icmp-frames {repl_icmp}\n",
        tl.epochs.len(),
        spread(cycle),
        spread(hold),
        spread(release_latency),
        durations(&tm.block),
        durations(&tm.release),
        durations(&tm.ack),
    ))
}

pub fn run(out: &Path, scenario: &str, planted: bool) -> Result<()> {
    // Fail before the run if the expectation is missing.
    expected_codes(scenario)?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    rig.boot_vm(
        PRIMARY,
        GUEST_IP,
        GUEST_MAC,
        crate::qemu::Knobs::default(),
        None,
    )?;
    let emit_label = rig.start_node_capture(PRIMARY, GUEST_PORT)?;

    // Ungated baseline.
    let t0 = Instant::now();
    let st = client_run(
        &mut rig,
        &harness,
        &out.join("baseline-client.log"),
        BASELINE_TXNS,
    )?
    .wait()
    .map_err(|e| format!("baseline client: {e}"))?;
    let base = t0.elapsed();
    ensure(st.success(), || format!("baseline client {st}"))?;

    // Gated.
    let install_t = rig.gate_install(PRIMARY, gate::LIMIT_BYTES)?;
    let t0 = Instant::now();
    let mut client = client_run(&mut rig, &harness, &out.join("client.log"), GATED_TXNS)?;
    let mut tm = Timings::default();
    let client_st = loop {
        if let Some(st) = client.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if t0.elapsed() > GATED_TIMEOUT {
            let _ = client.kill();
            let _ = client.wait();
            return Err(format!("gated client not done within {GATED_TIMEOUT:?}"));
        }
        epoch(&mut rig, planted, false, &mut tm)?;
    };
    let gated = t0.elapsed();
    ensure(client_st.success(), || format!("gated client {client_st}"))?;
    epoch(&mut rig, planted, true, &mut tm)?;
    rig.gate_open()?;
    thread::sleep(OPEN_SETTLE);
    let end_t = now_ns();
    let seen = rig.stop_captures()?;

    let (frames, verdict, exit) =
        gate_verdict(&rig, &harness, out, rig.captured(&emit_label)?, install_t)?;

    let log_text =
        fs::read_to_string(out.join("gate.log")).map_err(|e| format!("gate.log: {e}"))?;
    let log = GateLog::parse(&log_text, "gate.log").map_err(|e| e.to_string())?;
    let repl_icmp = seen
        .iter()
        .filter(|s| s.link == "primary-repl" && s.headers.ip_proto == Some(1))
        .filter(|s| (install_t..end_t).contains(&s.t))
        .count();
    let tput = |n: u64, d: Duration| n as f64 / d.as_secs_f64();
    let m = format!(
        "{}throughput-ungated {:.1} txn/s ({BASELINE_TXNS} in {:.3} s)\nthroughput-gated {:.1} txn/s ({GATED_TXNS} in {:.3} s)\n",
        metrics(&log, &frames, &tm, repl_icmp)?,
        tput(BASELINE_TXNS, base),
        base.as_secs_f64(),
        tput(GATED_TXNS, gated),
        gated.as_secs_f64(),
    );
    write_new(&out.join("gate-metrics"), &m)?;
    say(&format!("{scenario}: metrics\n{m}"));
    expect_gate(scenario, &verdict, exit)?;
    ensure(repl_icmp > 0, || {
        "no ICMP on primary-repl while gated".into()
    })
}

/// After the captures stopped: write `frames` (the emitter capture `emit`,
/// before the gate, and the gated uplink's switch capture, from `since`),
/// run the gate oracle (`bennu-harness gate-check`) and write
/// `gate-verdict`. Returns the frames, the verdict text and the oracle's
/// exit code.
pub(crate) fn gate_verdict(
    rig: &Rig,
    harness: &Path,
    out: &Path,
    emit: &[pcap::Frame],
    since: u64,
) -> Result<(Frames, String, Option<i32>)> {
    let frames = Frames {
        emit: to_frames(emit, since),
        switch: to_frames(rig.captured(SWITCH_LINK)?, since),
    };
    write_new(&out.join("frames"), &frames.render())?;
    let v = Command::new(harness)
        .args(["gate-check", "--run"])
        .arg(out)
        .output()
        .map_err(|e| format!("gate-check: {e}"))?;
    let verdict = String::from_utf8_lossy(&v.stdout).into_owned();
    write_new(&out.join("gate-verdict"), &verdict)?;
    Ok((frames, verdict, v.status.code()))
}

/// Fail unless the gate oracle's verdict and reason codes are what
/// `acceptance/gate.expected` says for `scenario`, with the matching exit.
pub(crate) fn expect_gate(scenario: &str, verdict: &str, exit: Option<i32>) -> Result<()> {
    let (want_verdict, want_codes) = expected_codes(scenario)?;
    let got_verdict = verdict
        .lines()
        .find_map(|l| l.strip_prefix("verdict "))
        .unwrap_or("none")
        .to_string();
    let mut got_codes: Vec<String> = Vec::new();
    for c in verdict.lines().filter_map(|l| l.strip_prefix("reason ")) {
        let c = c.split(' ').next().unwrap_or("").to_string();
        if !got_codes.contains(&c) {
            got_codes.push(c);
        }
    }
    let exit_ok = match got_verdict.as_str() {
        "PASS" => exit == Some(0),
        "FAIL" => exit == Some(1),
        _ => false,
    };
    ensure(
        got_verdict == want_verdict && got_codes == want_codes && exit_ok,
        || {
            format!(
                "{scenario}: oracle says {got_verdict} {got_codes:?} (exit {exit:?}), acceptance/gate.expected wants {want_verdict} {want_codes:?}:\n{verdict}"
            )
        },
    )?;
    say(&format!(
        "{scenario}: gate oracle says {got_verdict} {got_codes:?}, as acceptance/gate.expected wants"
    ));
    // The first finding of each code, and how many there are; all of them
    // are in gate-verdict.
    for c in &got_codes {
        let prefix = format!("reason {c} ");
        let mut of_code = verdict.lines().filter(|l| l.starts_with(&prefix));
        if let Some(first) = of_code.next() {
            say(&format!("{scenario}: {first} (+{} more)", of_code.count()));
        }
    }
    Ok(())
}
