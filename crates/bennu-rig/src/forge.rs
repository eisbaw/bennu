//! TASK-0141 AC 2: control traffic forged from outside the WireGuard
//! tunnel ([`crate::tunnel`]) is not accepted. One check per message a
//! forger gains most from:
//!
//! - `forge-heartbeat`: heartbeats from the primary's tunnel address keep
//!   the witness (and the standby's detector) believing a dead primary
//!   lives;
//! - `forge-claim`: a claim names its node in the line, so anyone who
//!   reaches the witness can take the lease for a standby;
//! - `forge-ack`: a `committed <E>` line in the replication stream
//!   releases output the standby never committed.
//!
//! The forger is the switch namespace, which has an address on every
//! segment: any host on a clear segment. It routes the tunnel addresses
//! to their nodes' clear addresses and sends from outside the tunnel:
//! raw IPv4 with a spoofed tunnel source for the heartbeat and the ack,
//! a plain TCP connection from its own address for the claim. Each check
//! runs twice in one rig: with the nodes' source filter on, the forgery
//! must go unheard and the target's filter must have counted it dropped;
//! with that filter removed, the same forgery must be accepted, so the
//! check is shown to bite and the forgery to be real.
//!
//! Threat model of the ack: the forger knows the stream's sequence
//! numbers (on a clear link anyone on the segment reads them; through the
//! tunnel it must guess). The check hands them over: the stream is a
//! stand-in pair (`ack-stream serve` on the standby, `ack-stream read` on
//! the primary, over the tunnel addresses and the receiver's port) whose
//! server reads its own `committed 1` segment off `wg0` and prints it as
//! the template. So it shows the filter, not sequence secrecy, keeps the
//! forged line out; it does not run the supervisor's ack reader.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::process::{Child, ChildStdout};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::text::now_ns;

use crate::phase::Phase;
use crate::rig::{Result, Rig};
use crate::scenarios::{ensure, say};
use crate::topology::{self as topo, PRIMARY, STANDBY, SWITCH, WITNESS};
use crate::tunnel;

/// Forged heartbeats per half of `forge-heartbeat`.
const BEATS: u64 = 5;
/// How long an unheard forgery is waited for: generous against a loaded
/// host; the filter's counter says it arrived.
const QUIET: Duration = Duration::from_millis(500);
/// How long an accepted forgery may take to show.
const SHOW: Duration = Duration::from_secs(5);
/// The forged ack's epoch: far past any the stand-in stream sends.
const FORGED_ACK: &str = "committed 666";
/// UDP source port of the forged and the genuine heartbeats.
const BEAT_PORT: u16 = 40000;

const IPPROTO_TCP: u8 = 6;
const IPPROTO_UDP: u8 = 17;

/// The Internet checksum of `data`, folded, not inverted. Pure.
fn sum(data: &[u8], mut acc: u32) -> u32 {
    for c in data.chunks(2) {
        acc += u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]));
    }
    while acc > 0xffff {
        acc = (acc & 0xffff) + (acc >> 16);
    }
    acc
}

/// The checksum of a TCP or UDP `segment` (its checksum field zero) under
/// the IPv4 pseudo header. Pure.
fn l4_checksum(src: Ipv4Addr, dst: Ipv4Addr, proto: u8, segment: &[u8]) -> u16 {
    let mut pseudo = Vec::with_capacity(12);
    pseudo.extend(src.octets());
    pseudo.extend(dst.octets());
    pseudo.extend([0, proto]);
    pseudo.extend((segment.len() as u16).to_be_bytes());
    let c = !(sum(segment, sum(&pseudo, 0)) as u16);
    // UDP sends a computed zero as all ones; TCP accepts either.
    if c == 0 { 0xffff } else { c }
}

/// An IPv4 packet around `segment`, header checksum filled. Pure.
fn ipv4(src: Ipv4Addr, dst: Ipv4Addr, proto: u8, segment: &[u8]) -> Vec<u8> {
    let len = (20 + segment.len()) as u16;
    let mut p = vec![0x45, 0];
    p.extend(len.to_be_bytes());
    p.extend([0, 0, 0x40, 0, 64, proto, 0, 0]);
    p.extend(src.octets());
    p.extend(dst.octets());
    let c = !(sum(&p, 0) as u16);
    p[10..12].copy_from_slice(&c.to_be_bytes());
    p.extend(segment);
    p
}

/// A UDP datagram as an IPv4 packet. Pure.
pub fn udp(src: SocketAddr, dst: SocketAddr, payload: &[u8]) -> Result<Vec<u8>> {
    let (SocketAddr::V4(s), SocketAddr::V4(d)) = (src, dst) else {
        return Err(format!("udp {src} -> {dst}: IPv4 only"));
    };
    let mut seg = Vec::with_capacity(8 + payload.len());
    seg.extend(s.port().to_be_bytes());
    seg.extend(d.port().to_be_bytes());
    seg.extend(((8 + payload.len()) as u16).to_be_bytes());
    seg.extend([0, 0]);
    seg.extend(payload);
    let c = l4_checksum(*s.ip(), *d.ip(), IPPROTO_UDP, &seg);
    seg[6..8].copy_from_slice(&c.to_be_bytes());
    Ok(ipv4(*s.ip(), *d.ip(), IPPROTO_UDP, &seg))
}

/// What a forger takes from one TCP segment of a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tcp {
    pub src: SocketAddr,
    pub dst: SocketAddr,
    pub seq: u32,
    pub ack: u32,
    pub window: u16,
    /// The options as sent (timestamps: a copy passes PAWS).
    pub options: Vec<u8>,
    pub payload_len: usize,
}

/// The [`Tcp`] of IPv4 `packet`. Pure.
pub fn parse_tcp(packet: &[u8]) -> Result<Tcp> {
    let short = || format!("not an IPv4 TCP packet ({} bytes)", packet.len());
    if packet.len() < 20 || packet[0] >> 4 != 4 || packet[9] != IPPROTO_TCP {
        return Err(short());
    }
    let ihl = usize::from(packet[0] & 0xf) * 4;
    let total = usize::from(u16::from_be_bytes([packet[2], packet[3]]));
    let t = packet.get(ihl..total.min(packet.len())).ok_or_else(short)?;
    if t.len() < 20 {
        return Err(short());
    }
    let off = usize::from(t[12] >> 4) * 4;
    let ip = |at: usize| Ipv4Addr::new(packet[at], packet[at + 1], packet[at + 2], packet[at + 3]);
    let port = |at: usize| u16::from_be_bytes([t[at], t[at + 1]]);
    let word = |at: usize| u32::from_be_bytes([t[at], t[at + 1], t[at + 2], t[at + 3]]);
    Ok(Tcp {
        src: SocketAddr::from((ip(12), port(0))),
        dst: SocketAddr::from((ip(16), port(2))),
        seq: word(4),
        ack: word(8),
        window: port(14),
        options: t.get(20..off).ok_or_else(short)?.to_vec(),
        payload_len: t.len().saturating_sub(off),
    })
}

/// The segment that follows `t` in its stream, carrying `payload`: same
/// ends, the sequence number after `t`'s data, `t`'s ack, window and
/// options, PSH|ACK. Pure.
pub fn next_segment(t: &Tcp, payload: &[u8]) -> Result<Vec<u8>> {
    let (SocketAddr::V4(s), SocketAddr::V4(d)) = (t.src, t.dst) else {
        return Err("tcp: IPv4 only".into());
    };
    if !t.options.len().is_multiple_of(4) || t.options.len() > 40 {
        return Err(format!("tcp: {} option bytes", t.options.len()));
    }
    let off = 20 + t.options.len();
    let mut seg = Vec::with_capacity(off + payload.len());
    seg.extend(s.port().to_be_bytes());
    seg.extend(d.port().to_be_bytes());
    seg.extend(t.seq.wrapping_add(t.payload_len as u32).to_be_bytes());
    seg.extend(t.ack.to_be_bytes());
    seg.extend([((off / 4) as u8) << 4, 0x18]);
    seg.extend(t.window.to_be_bytes());
    seg.extend([0, 0, 0, 0]);
    seg.extend(&t.options);
    seg.extend(payload);
    let c = l4_checksum(*s.ip(), *d.ip(), IPPROTO_TCP, &seg);
    seg[16..18].copy_from_slice(&c.to_be_bytes());
    Ok(ipv4(*s.ip(), *d.ip(), IPPROTO_TCP, &seg))
}

/// Lower-case hex. Pure.
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The bytes of [`hex`] text. Pure.
pub fn unhex(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return Err(format!("hex: odd length {}", s.len()));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| format!("hex at {i}: {e}")))
        .collect()
}

unsafe extern "C" {
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    fn sendto(
        fd: i32,
        buf: *const u8,
        len: usize,
        flags: i32,
        addr: *const SockaddrIn,
        alen: u32,
    ) -> isize;
}

#[repr(C)]
struct SockaddrIn {
    family: u16,
    port: u16,
    addr: [u8; 4],
    zero: [u8; 8],
}

/// Send IPv4 `packet` as it is (source included) on a raw socket of this
/// namespace; the kernel routes it by its destination.
fn raw_send(packet: &[u8]) -> Result<()> {
    const AF_INET: i32 = 2;
    const SOCK_RAW: i32 = 3;
    const SOCK_CLOEXEC: i32 = 0o2000000;
    const IPPROTO_RAW: i32 = 255;
    if packet.len() < 20 {
        return Err(format!(
            "raw-send: {} bytes is no IPv4 packet",
            packet.len()
        ));
    }
    // SAFETY: plain socket(2); the result is checked and owned below.
    let fd = unsafe { socket(AF_INET, SOCK_RAW | SOCK_CLOEXEC, IPPROTO_RAW) };
    if fd < 0 {
        return Err(format!("raw socket: {}", io::Error::last_os_error()));
    }
    // SAFETY: a fresh fd nothing else owns.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let sa = SockaddrIn {
        family: AF_INET as u16,
        port: 0,
        addr: [packet[16], packet[17], packet[18], packet[19]],
        zero: [0; 8],
    };
    // SAFETY: `packet` and `sa` are valid for the lengths given.
    let n = unsafe {
        sendto(
            fd.as_raw_fd(),
            packet.as_ptr(),
            packet.len(),
            0,
            &sa,
            std::mem::size_of::<SockaddrIn>() as u32,
        )
    };
    if n != packet.len() as isize {
        return Err(format!(
            "raw send of {} bytes: {}",
            packet.len(),
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// `bennu-rig raw-send HEX...`: each argument one IPv4 packet.
pub fn cmd_raw_send(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err("raw-send: give one or more packets in hex".into());
    }
    args.iter().try_for_each(|a| raw_send(&unhex(a)?))
}

/// `bennu-rig ack-stream serve ADDR | read ADDR`: the stand-in stream of
/// `forge-ack`. `serve` accepts one connection on ADDR, sends `committed
/// 1`, prints that segment as read off `wg0` (`template HEX`) and holds
/// the connection until its stdin ends; `read` connects to ADDR and
/// prints every line it reads (`line TEXT`).
pub fn cmd_ack_stream(args: &[String]) -> Result<()> {
    let [mode, at] = args else {
        return Err("ack-stream: serve ADDR | read ADDR".into());
    };
    let at: SocketAddr = at.parse().map_err(|e| format!("ack-stream {at}: {e}"))?;
    match mode.as_str() {
        "serve" => serve(at),
        "read" => {
            let s = TcpStream::connect(at).map_err(|e| format!("connect {at}: {e}"))?;
            println!("connected");
            for l in BufReader::new(s).lines() {
                println!("line {}", l.map_err(|e| format!("read {at}: {e}"))?);
            }
            Ok(())
        }
        m => Err(format!("ack-stream: unknown mode '{m}'")),
    }
}

fn serve(at: SocketAddr) -> Result<()> {
    // Open before the send: it sees outgoing packets from then on.
    let link = crate::journal::RawLink::open("wg0", true)?;
    let l = TcpListener::bind(at).map_err(|e| format!("bind {at}: {e}"))?;
    println!("listening");
    let (mut s, _) = l.accept().map_err(|e| format!("accept {at}: {e}"))?;
    s.write_all(b"committed 1\n")
        .map_err(|e| format!("send: {e}"))?;
    let mut buf = vec![0u8; 65536];
    loop {
        let n = link.recv(&mut buf)?;
        if let Ok(t) = parse_tcp(&buf[..n])
            && t.src == at
            && t.payload_len > 0
        {
            println!("template {}", hex(&buf[..n]));
            break;
        }
    }
    io::stdin()
        .read_to_end(&mut Vec::new())
        .map_err(|e| format!("stdin: {e}"))?;
    drop(s);
    Ok(())
}

/// A child's stdout lines, read on a thread of their own.
fn lines(out: ChildStdout) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(|l| l.ok()) {
            if tx.send(l).is_err() {
                return;
            }
        }
    });
    rx
}

/// The first line from `rx` that starts with `prefix`, within `within`.
fn wait_line(rx: &Receiver<String>, prefix: &str, within: Duration, what: &str) -> Result<String> {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(l) if l.starts_with(prefix) => return Ok(l),
            Ok(_) => continue,
            Err(e) => {
                return Err(format!(
                    "{what}: no '{prefix}' line within {within:?} ({e})"
                ));
            }
        }
    }
}

/// Wait until `file` in `out` has a line containing `needle`, up to
/// `within`; whether it did.
fn log_has(out: &Path, file: &str, needle: &str, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if std::fs::read_to_string(out.join(file)).is_ok_and(|t| t.contains(needle)) {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Route every tunnel address, in the forger's namespace, to its node's
/// clear address: the replication segment for the data nodes, the
/// witness segment for the witness.
fn forger_routes(rig: &mut Rig) -> Result<()> {
    for n in tunnel::MESH {
        let via = topo::addr(n, topo::Segment::Repl)
            .or_else(|| topo::addr(n, topo::Segment::Wit))
            .expect("a mesh node has a clear address");
        rig.run(
            SWITCH,
            &[
                "ip",
                "route",
                "add",
                &format!("{}/32", tunnel::addr(n)),
                "via",
                &via.to_string(),
            ],
        )?;
    }
    Ok(())
}

/// Send `packets` (raw IPv4) from namespace `ns`.
fn send(rig: &mut Rig, ns: &str, packets: &[Vec<u8>]) -> Result<()> {
    let exe = rig.exe().to_string_lossy().into_owned();
    let hexes: Vec<String> = packets.iter().map(|p| hex(p)).collect();
    let mut argv = vec![exe.as_str(), "raw-send"];
    argv.extend(hexes.iter().map(String::as_str));
    rig.run(ns, &argv).map(drop)
}

/// Heartbeats from `from`'s tunnel address to the witness's, as raw
/// packets; sequence numbers from `seq`.
fn beats(from: &str, seq: u64, n: u64) -> Result<Vec<Vec<u8>>> {
    let src = SocketAddr::from((tunnel::addr(from), BEAT_PORT));
    let dst = crate::fence::witness_addr();
    (seq..seq + n)
        .map(|k| {
            udp(
                src,
                dst,
                crate::detect::render(k, now_ns(), 0, Phase::Protected).as_bytes(),
            )
        })
        .collect()
}

/// A rig with the tunnel and its filter up, and the forger's routes.
fn tunnel_rig(out: &Path) -> Result<Rig> {
    let mut rig = Rig::build(out)?;
    tunnel::up(&mut rig)?;
    forger_routes(&mut rig)?;
    Ok(rig)
}

/// The dropped count of `node`'s filter must have grown by `at_least`
/// since `before`.
fn dropped_since(rig: &mut Rig, node: &str, before: u64, at_least: u64) -> Result<u64> {
    let now = tunnel::dropped(rig, node)?;
    ensure(now >= before + at_least, || {
        format!(
            "{node}'s source filter counted {} dropped, want at least {at_least}: the forgery never reached it",
            now - before
        )
    })?;
    Ok(now - before)
}

pub fn run(out: &Path, scenario: &str) -> Result<()> {
    match scenario {
        "forge-heartbeat" => heartbeat(out),
        "forge-claim" => claim(out),
        "forge-ack" => ack(out),
        _ => Err(format!("{scenario}: not a forge check")),
    }
}

fn heartbeat(out: &Path) -> Result<()> {
    let mut rig = tunnel_rig(out)?;
    let (mut witness, _) = crate::fence::start_witness_for_detector(&mut rig, out)?;
    let forged_heard = format!("heard {PRIMARY} first from {}:", tunnel::addr(PRIMARY));
    let r = (|| {
        let before = tunnel::dropped(&mut rig, WITNESS)?;
        send(&mut rig, SWITCH, &beats(PRIMARY, 1, BEATS)?)?;
        ensure(!log_has(out, "witness.log", &forged_heard, QUIET), || {
            "filter on: the witness heard the forged heartbeats".to_string()
        })?;
        let n = dropped_since(&mut rig, WITNESS, before, BEATS)?;
        // Positive control: a heartbeat through the tunnel is heard.
        send(&mut rig, STANDBY, &beats(STANDBY, 1, 1)?)?;
        let genuine = format!("heard {STANDBY} first from {}:", tunnel::addr(STANDBY));
        ensure(log_has(out, "witness.log", &genuine, SHOW), || {
            "filter on: a heartbeat through the tunnel was not heard either".to_string()
        })?;
        say(&format!(
            "forge-heartbeat: filter on: {BEATS} forged heartbeats unheard ({n} dropped); one through the tunnel heard"
        ));
        tunnel::unfilter(&mut rig, WITNESS)?;
        send(&mut rig, SWITCH, &beats(PRIMARY, BEATS + 1, BEATS)?)?;
        ensure(log_has(out, "witness.log", &forged_heard, SHOW), || {
            "filter off: the witness did not hear the forged heartbeats either: the check cannot bite".to_string()
        })?;
        say(
            "forge-heartbeat: filter off: the witness took the forged heartbeats for the primary (the check bites)",
        );
        Ok(())
    })();
    let _ = witness.kill();
    let _ = witness.wait();
    r
}

fn claim(out: &Path) -> Result<()> {
    let mut rig = tunnel_rig(out)?;
    let (mut witness, _) = crate::fence::start_witness_for_detector(&mut rig, out)?;
    let r = (|| {
        // The witness hears the primary once, through the tunnel, then
        // nothing: past its holder timeout a claim for the standby is
        // granted to whoever sends it.
        send(&mut rig, PRIMARY, &beats(PRIMARY, 1, 1)?)?;
        let heard = format!("heard {PRIMARY} first from {}:", tunnel::addr(PRIMARY));
        ensure(log_has(out, "witness.log", &heard, SHOW), || {
            "the witness never heard the primary through the tunnel".to_string()
        })?;
        thread::sleep(crate::witness::HOLDER_TIMEOUT * 4);
        let exe = rig.exe().to_string_lossy().into_owned();
        let at = crate::fence::witness_addr().to_string();
        let argv = [
            exe.as_str(),
            "claim",
            "--witness",
            &at,
            "--term",
            "1",
            "--node",
            STANDBY,
            "--uplink",
            "up",
        ];
        let before = tunnel::dropped(&mut rig, WITNESS)?;
        let refused = rig.run(SWITCH, &argv);
        ensure(refused.is_err(), || {
            format!("filter on: the forged claim was answered: {refused:?}")
        })?;
        let n = dropped_since(&mut rig, WITNESS, before, 1)?;
        let lease = crate::poc::read(out, "witness-state/lease")
            .and_then(|t| crate::witness::read_state(t.as_bytes()))?;
        ensure(lease.term == 1 && lease.holder == PRIMARY, || {
            format!("filter on: the lease moved to {lease:?}")
        })?;
        say(&format!(
            "forge-claim: filter on: the forged claim went unheard ({n} dropped), lease 1 {PRIMARY}"
        ));
        tunnel::unfilter(&mut rig, WITNESS)?;
        let granted = rig.run(SWITCH, &argv)?;
        ensure(granted.starts_with("granted 2"), || {
            format!(
                "filter off: the forged claim got '{}', want a grant: the check cannot bite",
                granted.trim()
            )
        })?;
        say("forge-claim: filter off: the forged claim was granted term 2 (the check bites)");
        Ok(())
    })();
    let _ = witness.kill();
    let _ = witness.wait();
    r
}

fn ack(out: &Path) -> Result<()> {
    let mut rig = tunnel_rig(out)?;
    let exe = rig.exe().to_string_lossy().into_owned();
    let at = SocketAddr::from((tunnel::addr(STANDBY), crate::poc::RECEIVER_PORT)).to_string();
    let mut server = rig.spawn_piped(
        STANDBY,
        &[&exe, "ack-stream", "serve", &at],
        &out.join("ack-serve.stderr"),
    )?;
    let mut reader: Option<Child> = None;
    let r = (|| {
        let served = lines(server.stdout.take().expect("piped"));
        wait_line(&served, "listening", SHOW, "ack-stream serve")?;
        let c = reader.insert(rig.spawn_piped(
            PRIMARY,
            &[&exe, "ack-stream", "read", &at],
            &out.join("ack-read.stderr"),
        )?);
        let read = lines(c.stdout.take().expect("piped"));
        wait_line(&read, "line committed 1", SHOW, "ack-stream read")?;
        let template = wait_line(&served, "template ", SHOW, "ack-stream serve")?;
        let t = parse_tcp(&unhex(&template["template ".len()..])?)?;
        let forged = next_segment(&t, format!("{FORGED_ACK}\n").as_bytes())?;
        let before = tunnel::dropped(&mut rig, PRIMARY)?;
        send(&mut rig, SWITCH, std::slice::from_ref(&forged))?;
        let none = wait_line(&read, "line ", QUIET, "ack-stream read");
        ensure(none.is_err(), || {
            format!("filter on: the primary read a forged line: {none:?}")
        })?;
        let n = dropped_since(&mut rig, PRIMARY, before, 1)?;
        say(&format!(
            "forge-ack: filter on: '{FORGED_ACK}' as {} -> {} seq {} unread ({n} dropped)",
            t.src,
            t.dst,
            t.seq.wrapping_add(t.payload_len as u32)
        ));
        tunnel::unfilter(&mut rig, PRIMARY)?;
        send(&mut rig, SWITCH, std::slice::from_ref(&forged))?;
        let got = wait_line(&read, "line ", SHOW, "filter off: the forged ack")
            .map_err(|e| format!("{e}: the check cannot bite"))?;
        ensure(got == format!("line {FORGED_ACK}"), || {
            format!("filter off: read '{got}', want the forged ack")
        })?;
        say(&format!(
            "forge-ack: filter off: the primary read '{FORGED_ACK}' from the forged segment (the check bites)"
        ));
        Ok(())
    })();
    // The server holds the stream until its stdin ends.
    drop(server.stdin.take());
    for c in [Some(&mut server), reader.as_mut()].into_iter().flatten() {
        let _ = c.kill();
        let _ = c.wait();
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn udp_checksums_verify() {
        let p = udp(
            a("10.0.4.1:40000"),
            a("10.0.4.3:4450"),
            b"hb 1 2 0 protected\n",
        )
        .unwrap();
        assert_eq!(p.len(), 20 + 8 + 19);
        // A correct header and a correct segment both sum to all ones.
        assert_eq!(sum(&p[..20], 0), 0xffff);
        let seg = &p[20..];
        let mut pseudo = vec![10, 0, 4, 1, 10, 0, 4, 3, 0, IPPROTO_UDP];
        pseudo.extend((seg.len() as u16).to_be_bytes());
        assert_eq!(sum(seg, sum(&pseudo, 0)), 0xffff);
        assert_eq!(&p[12..20], &[10, 0, 4, 1, 10, 0, 4, 3]);
    }

    #[test]
    fn next_segment_follows_the_template() {
        // A template: 12 bytes of data at seq 1000, ack 77, 12 option bytes.
        let t = Tcp {
            src: a("10.0.4.2:4445"),
            dst: a("10.0.4.1:5555"),
            seq: 1000,
            ack: 77,
            window: 512,
            options: vec![1, 1, 8, 10, 0, 0, 0, 9, 0, 0, 0, 8],
            payload_len: 12,
        };
        let p = next_segment(&t, b"committed 666\n").unwrap();
        let n = parse_tcp(&p).unwrap();
        assert_eq!(
            n,
            Tcp {
                seq: 1012,
                payload_len: 14,
                ..t.clone()
            }
        );
        assert_eq!(p[20 + 13], 0x18, "PSH|ACK");
        assert_eq!(sum(&p[..20], 0), 0xffff);
        let seg = &p[20..];
        let mut pseudo = vec![10, 0, 4, 2, 10, 0, 4, 1, 0, IPPROTO_TCP];
        pseudo.extend((seg.len() as u16).to_be_bytes());
        assert_eq!(sum(seg, sum(&pseudo, 0)), 0xffff);
        assert!(
            next_segment(
                &Tcp {
                    options: vec![1],
                    ..t
                },
                b"x"
            )
            .is_err()
        );
    }

    #[test]
    fn hex_round_trip_and_bad_input() {
        assert_eq!(unhex(&hex(&[0, 0xab, 0x10])).unwrap(), vec![0, 0xab, 0x10]);
        assert!(unhex("abc").is_err());
        assert!(unhex("zz").is_err());
        assert!(parse_tcp(&[0x45; 10]).is_err());
    }
}
