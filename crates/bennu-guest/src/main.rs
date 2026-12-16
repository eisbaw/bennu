//! `bennu-guest`: PID 1 of the RAM-only reference guest (`nix/guest.nix`).
//!
//! Configures the network from the kernel command line, then serves the
//! transaction protocol (`acceptance/FORMATS.md`) from a record store in
//! guest RAM. The kernel passes unknown `name=value` boot parameters to init
//! as environment variables; the host generates them in one place
//! (`bennu-rig`'s `qemu.rs`), so the guest image carries no addresses.
//!
//! As PID 1, returning panics the kernel; the host runs QEMU with
//! `panic=-1` and `-no-reboot`, so any failure here ends the VM loudly.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};

use bennu_wire::Store;

mod bench;
mod kv;

/// Statically linked busybox in the initramfs; only its `ip` applet is used.
const BUSYBOX: &str = "/bin/busybox";
/// The guest's one NIC (virtio-net).
const NIC: &str = "eth0";
/// Printed once the server accepts connections: the host's boot-done signal.
const READY: &str = "bennu-guest: listening";

/// Boot configuration, from init's environment.
#[derive(Debug, PartialEq, Eq)]
struct Config {
    /// `bennu_ip=A.B.C.D/N`: address of eth0.
    ip: Ipv4Addr,
    prefix: u8,
    /// `bennu_port=N`: TCP port of the transaction server.
    port: u16,
    /// `bennu_forget_seq=N`: planted bug for the host's negative control.
    /// ACK transaction seq N, then drop it from the store, so the ID query
    /// misses an acknowledged ID. Absent in every honest run.
    forget_seq: Option<u64>,
    /// `bennu_writer=PAGES:MS[:SPAN[:THREADS]]`: a RAM-heavy workload for cut-policy
    /// measurements. Every MS milliseconds a thread writes one byte into
    /// each of the next PAGES pages of its own SPAN-page buffer, wrapping
    /// at its end. SPAN defaults to PAGES: the same pages every time, a
    /// fixed working set; a larger SPAN makes the set dirtied since the
    /// last cut grow with time, up to SPAN. THREADS (default 1) such
    /// threads, each on its own buffer; only the first reports its work.
    /// Absent: no such thread.
    writer: Option<Writer>,
    /// `bennu_kv=OPS:MS`: a key-value store under a skewed write load
    /// ([`kv`]). Absent: no such thread.
    kv: Option<kv::Kv>,
    /// `bennu_marker=1`: one page of guest RAM written at boot and once
    /// more on the first accepted connection, nothing else
    /// (`bennu_wire::marker`), for the rig's dirty-tracking checks.
    marker: bool,
    /// `bennu_udp=N:BYTES:MS`: every MS milliseconds, N UDP datagrams of
    /// BYTES payload to the subnet broadcast, port [`UDP_PORT`]: a steady
    /// egress stream like a tunnel's (no ARP, nobody answers). Absent: none.
    udp: Option<Udp>,
    /// `bennu_bench=cpu|mem:MIB`: a throughput benchmark that never sleeps
    /// ([`bench`]). Absent: none.
    bench: Option<bench::Bench>,
}

fn parse_config(get: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
    let need = |k: &str| get(k).ok_or_else(|| format!("boot parameter {k}= missing"));
    let ip = need("bennu_ip")?;
    let (addr, prefix) = ip
        .split_once('/')
        .ok_or_else(|| format!("bennu_ip={ip}: want A.B.C.D/N"))?;
    let ip_addr = addr
        .parse()
        .map_err(|e| format!("bennu_ip={ip}: address: {e}"))?;
    let prefix: u8 = prefix
        .parse()
        .ok()
        .filter(|p| *p <= 32)
        .ok_or_else(|| format!("bennu_ip={ip}: prefix must be 0..=32"))?;
    let port = need("bennu_port")?;
    let port = port
        .parse()
        .map_err(|e| format!("bennu_port={port}: {e}"))?;
    let forget_seq = match get("bennu_forget_seq") {
        None => None,
        Some(s) => Some(
            s.parse()
                .map_err(|e| format!("bennu_forget_seq={s}: {e}"))?,
        ),
    };
    let writer = match get("bennu_writer") {
        None => None,
        Some(s) => Some(parse_writer(&s).ok_or_else(|| {
            format!("bennu_writer={s}: want PAGES:MS[:SPAN[:THREADS]], all > 0, SPAN >= PAGES")
        })?),
    };
    let kv = match get("bennu_kv") {
        None => None,
        Some(s) => {
            Some(kv::parse(&s).ok_or_else(|| format!("bennu_kv={s}: want OPS:MS, both > 0"))?)
        }
    };
    let udp = match get("bennu_udp") {
        None => None,
        Some(s) => Some(parse_udp(&s).ok_or_else(|| {
            format!("bennu_udp={s}: want N:BYTES:MS, all > 0, BYTES <= {UDP_MAX}")
        })?),
    };
    let bench = match get("bennu_bench") {
        None => None,
        Some(s) => Some(
            bench::parse(&s)
                .ok_or_else(|| format!("bennu_bench={s}: want cpu or mem:MIB, MIB > 0"))?,
        ),
    };
    let marker = match get("bennu_marker").as_deref() {
        None => false,
        Some("1") => true,
        Some(s) => return Err(format!("bennu_marker={s}: want 1")),
    };
    Ok(Config {
        ip: ip_addr,
        prefix,
        port,
        forget_seq,
        writer,
        kv,
        marker,
        udp,
        bench,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Writer {
    pages: usize,
    ms: u64,
    span: usize,
    threads: usize,
}

fn parse_writer(s: &str) -> Option<Writer> {
    let mut f = s.split(':');
    let pages: usize = f.next()?.parse().ok()?;
    let ms: u64 = f.next()?.parse().ok()?;
    let span: usize = match f.next() {
        None => pages,
        Some(v) => v.parse().ok()?,
    };
    let threads: usize = match f.next() {
        None => 1,
        Some(v) => v.parse().ok()?,
    };
    (f.next().is_none() && pages > 0 && ms > 0 && span >= pages && threads > 0).then_some(Writer {
        pages,
        ms,
        span,
        threads,
    })
}

/// Every `w.ms` milliseconds, write one byte into each of the next
/// `w.pages` pages of a `w.span`-page buffer, wrapping at its end;
/// forever. Volatile writes, so the compiler keeps every store. Only a
/// `report`ing thread prints its work (the rig reads one counter).
fn write_pages(w: Writer, report: bool) {
    const PAGE: usize = 4096;
    let mut buf = vec![0u8; w.span * PAGE];
    let (mut next, mut round) = (0usize, 0u8);
    let start = std::time::Instant::now();
    let (mut writes, mut next_report) = (0u64, std::time::Duration::from_secs(1));
    loop {
        let t = start.elapsed();
        if report && t >= next_report {
            report_work("writer", writes, t);
            next_report = t + std::time::Duration::from_secs(1);
        }
        writes += w.pages as u64;
        for _ in 0..w.pages {
            if next == 0 {
                round = round.wrapping_add(1);
            }
            // SAFETY: next < w.span, so next * PAGE < buf.len().
            unsafe { std::ptr::write_volatile(buf.as_mut_ptr().add(next * PAGE), round) };
            next = (next + 1) % w.span;
        }
        std::thread::sleep(std::time::Duration::from_millis(w.ms));
    }
}

/// Port of the UDP stream (`discard`): nothing listens.
const UDP_PORT: u16 = 9;
/// Largest payload: one 1500-byte frame with its IPv4 and UDP headers.
const UDP_MAX: usize = 1472;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Udp {
    count: usize,
    bytes: usize,
    ms: u64,
}

fn parse_udp(s: &str) -> Option<Udp> {
    let mut f = s.split(':');
    let count: usize = f.next()?.parse().ok()?;
    let bytes: usize = f.next()?.parse().ok()?;
    let ms: u64 = f.next()?.parse().ok()?;
    (f.next().is_none() && count > 0 && bytes > 0 && bytes <= UDP_MAX && ms > 0).then_some(Udp {
        count,
        bytes,
        ms,
    })
}

/// The subnet broadcast address of `ip`/`prefix`. Pure.
fn broadcast(ip: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
    Ipv4Addr::from(u32::from(ip) | !mask)
}

/// Every `u.ms` milliseconds send `u.count` datagrams of `u.bytes` to
/// `to`; forever. A send error (a full socket buffer) is ignored: the
/// stream is load, not data (no work report: the rig reads one workload).
fn send_udp(u: Udp, to: SocketAddr) {
    let sock = match std::net::UdpSocket::bind(("0.0.0.0", 0))
        .and_then(|s| s.set_broadcast(true).map(|()| s))
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("bennu-guest: udp: {e}");
            return;
        }
    };
    let payload = vec![0x5au8; u.bytes];
    loop {
        for _ in 0..u.count {
            let _ = sock.send_to(&payload, to);
        }
        std::thread::sleep(std::time::Duration::from_millis(u.ms));
    }
}

/// The guest's work so far, on the console for the rig's guest work rate
/// (`bennu-rig eval-report`): `bennu-guest: work <name> <count> <ms>`, the
/// ms on the guest's monotonic clock since the workload started.
fn report_work(name: &str, count: u64, since_start: std::time::Duration) {
    eprintln!(
        "bennu-guest: work {name} {count} {}",
        since_start.as_millis()
    );
}

/// The marker page (`bennu_marker=1`): one whole page of its own, never
/// freed, written only through [`MarkerPage::fill`].
struct MarkerPage(*mut u64);

impl MarkerPage {
    fn new() -> MarkerPage {
        use bennu_wire::marker::PAGE;
        let layout = std::alloc::Layout::from_size_align(PAGE, PAGE).expect("page layout");
        // SAFETY: non-zero size; checked for null below.
        let p = unsafe { std::alloc::alloc(layout) }.cast::<u64>();
        assert!(!p.is_null(), "marker page allocation failed");
        let m = MarkerPage(p);
        m.fill(bennu_wire::marker::BOOT);
        m
    }

    /// Every word of the page to `word`. Volatile, so each store happens.
    fn fill(&self, word: u64) {
        for i in 0..bennu_wire::marker::PAGE / 8 {
            // SAFETY: the page is ours, PAGE bytes, aligned to it.
            unsafe { std::ptr::write_volatile(self.0.add(i), word) };
        }
    }
}

fn ip(args: &[&str]) -> Result<(), String> {
    let out = Command::new(BUSYBOX)
        .arg("ip")
        .args(args)
        // output() would open /dev/null for stdin; the initramfs has only
        // /dev/console.
        .stdin(Stdio::inherit())
        .output()
        .map_err(|e| format!("{BUSYBOX} ip {}: {e}", args.join(" ")))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "ip {} failed ({}): {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn configure_network(c: &Config) -> Result<(), String> {
    ip(&["link", "set", "dev", "lo", "up"])?;
    ip(&["addr", "add", &format!("{}/{}", c.ip, c.prefix), "dev", NIC])?;
    ip(&["link", "set", "dev", NIC, "up"])
}

/// Serve one connection; with `forget`, drop that seq right after its ACK.
/// The client keeps one TXN in flight, so the record just ACKed is the
/// newest one in the store.
fn serve_connection(stream: &mut std::net::TcpStream, store: &Mutex<Store>, forget: Option<u64>) {
    loop {
        match bennu_wire::serve_one(stream, store) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                eprintln!("bennu-guest: connection: {e}");
                return;
            }
        }
        if let Some(seq) = forget {
            let mut s = store.lock().expect("record store mutex poisoned");
            if s.records().last().is_some_and(|r| r.id.seq == seq) {
                let r = s.pop_last().expect("checked non-empty");
                eprintln!("bennu-guest: PLANTED BUG: forgot acknowledged {}", r.id);
            }
        }
    }
}

fn run() -> Result<(), String> {
    let c = parse_config(|k| std::env::var(k).ok())?;
    // The rig checks this against the -smp it asked for: a uniprocessor
    // kernel would run on one vCPU and say nothing.
    let cpus = std::thread::available_parallelism().map_or(0, |n| n.get());
    eprintln!("bennu-guest: cpus {cpus}");
    configure_network(&c)?;
    let listen = SocketAddr::from((c.ip, c.port));
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    if let Some(seq) = c.forget_seq {
        eprintln!("bennu-guest: PLANTED BUG enabled: will forget seq {seq} after its ACK");
    }
    if let Some(w) = c.writer {
        eprintln!(
            "bennu-guest: writer: {} pages every {} ms over {} pages, {} thread(s)",
            w.pages, w.ms, w.span, w.threads
        );
        for i in 0..w.threads {
            std::thread::spawn(move || write_pages(w, i == 0));
        }
    }
    if let Some(k) = c.kv {
        eprintln!("bennu-guest: kv: {} puts every {} ms", k.ops, k.ms);
        std::thread::spawn(move || kv::run(k));
    }
    if let Some(u) = c.udp {
        let to = SocketAddr::from((broadcast(c.ip, c.prefix), UDP_PORT));
        eprintln!(
            "bennu-guest: udp: {} x {} bytes every {} ms to {to}",
            u.count, u.bytes, u.ms
        );
        std::thread::spawn(move || send_udp(u, to));
    }
    if let Some(b) = c.bench {
        eprintln!("bennu-guest: bench: {b:?}");
        std::thread::spawn(move || bench::run(b, report_work));
    }
    let mut marker = c.marker.then(|| {
        let m = MarkerPage::new();
        eprintln!("bennu-guest: marker page written");
        m
    });
    eprintln!("{READY} {listen}");
    let store = Arc::new(Mutex::new(Store::new()));
    loop {
        let (mut stream, _) = listener
            .accept()
            .map_err(|e| format!("accept on {listen}: {e}"))?;
        if let Some(m) = marker.take() {
            m.fill(bennu_wire::marker::HIT);
            eprintln!("bennu-guest: marker page hit");
        }
        let store = Arc::clone(&store);
        let forget = c.forget_seq;
        std::thread::spawn(move || serve_connection(&mut stream, &store, forget));
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bennu-guest: fatal: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        parse_config(|k| m.get(k).cloned())
    }

    #[test]
    fn parses_boot_parameters() {
        let c = cfg(&[("bennu_ip", "10.0.0.100/24"), ("bennu_port", "7000")]).unwrap();
        assert_eq!(
            c,
            Config {
                ip: Ipv4Addr::new(10, 0, 0, 100),
                prefix: 24,
                port: 7000,
                forget_seq: None,
                writer: None,
                kv: None,
                marker: false,
                udp: None,
                bench: None
            }
        );
        let c = cfg(&[
            ("bennu_ip", "10.0.0.100/24"),
            ("bennu_port", "7000"),
            ("bennu_forget_seq", "5"),
        ])
        .unwrap();
        assert_eq!(c.forget_seq, Some(5));
        let c = cfg(&[
            ("bennu_ip", "10.0.0.100/24"),
            ("bennu_port", "7000"),
            ("bennu_writer", "1024:10"),
        ])
        .unwrap();
        assert_eq!(
            c.writer,
            Some(Writer {
                pages: 1024,
                ms: 10,
                span: 1024,
                threads: 1
            })
        );
        assert_eq!(
            parse_writer("16:10:8192"),
            Some(Writer {
                pages: 16,
                ms: 10,
                span: 8192,
                threads: 1
            })
        );
        assert_eq!(parse_writer("16:10:16:4").map(|w| w.threads), Some(4));
        let c = cfg(&[
            ("bennu_ip", "10.0.0.100/24"),
            ("bennu_port", "7000"),
            ("bennu_marker", "1"),
        ])
        .unwrap();
        assert!(c.marker);
        let c = cfg(&[
            ("bennu_ip", "10.0.0.100/24"),
            ("bennu_port", "7000"),
            ("bennu_bench", "mem:64"),
        ])
        .unwrap();
        assert_eq!(c.bench, Some(bench::Bench::Mem { mib: 64 }));
        let bad = [
            ("bennu_ip", "10.0.0.1/24"),
            ("bennu_port", "1"),
            ("bennu_bench", "mem:0"),
        ];
        assert!(cfg(&bad).unwrap_err().contains("bennu_bench"));
        let bad = [
            ("bennu_ip", "10.0.0.1/24"),
            ("bennu_port", "1"),
            ("bennu_marker", "yes"),
        ];
        assert!(cfg(&bad).unwrap_err().contains("bennu_marker"));
    }

    #[test]
    fn udp_stream_parameters() {
        assert_eq!(
            parse_udp("50:1000:50"),
            Some(Udp {
                count: 50,
                bytes: 1000,
                ms: 50
            })
        );
        for bad in ["50:1000", "0:1:1", "1:1473:1", "1:1:0", "1:1:1:1"] {
            assert_eq!(parse_udp(bad), None, "{bad}");
        }
        assert_eq!(
            broadcast(Ipv4Addr::new(10, 0, 0, 100), 24),
            Ipv4Addr::new(10, 0, 0, 255)
        );
        assert_eq!(
            broadcast(Ipv4Addr::new(10, 0, 0, 100), 0),
            Ipv4Addr::BROADCAST
        );
    }

    #[test]
    fn rejects_missing_or_bad_parameters() {
        let e = |pairs: &[(&str, &str)]| cfg(pairs).unwrap_err();
        assert!(e(&[("bennu_port", "7000")]).contains("bennu_ip= missing"));
        assert!(e(&[("bennu_ip", "10.0.0.100/24")]).contains("bennu_port= missing"));
        assert!(e(&[("bennu_ip", "10.0.0.100"), ("bennu_port", "1")]).contains("A.B.C.D/N"));
        assert!(e(&[("bennu_ip", "10.0.0.100/33"), ("bennu_port", "1")]).contains("prefix"));
        assert!(e(&[("bennu_ip", "10.0.0/24"), ("bennu_port", "1")]).contains("address"));
        assert!(e(&[("bennu_ip", "10.0.0.1/24"), ("bennu_port", "70000")]).contains("bennu_port"));
        let bad_forget = [
            ("bennu_ip", "10.0.0.1/24"),
            ("bennu_port", "1"),
            ("bennu_forget_seq", "x"),
        ];
        assert!(e(&bad_forget).contains("bennu_forget_seq"));
        let bad_kv = [
            ("bennu_ip", "10.0.0.1/24"),
            ("bennu_port", "1"),
            ("bennu_kv", "20"),
        ];
        assert!(e(&bad_kv).contains("bennu_kv"));
        for w in [
            "1024",
            "0:10",
            "1024:0",
            "x:1",
            "16:10:8",
            "16:10:0",
            "1:1:1:0",
            "1:1:1:1:1",
            "1:1:x",
        ] {
            let bad = [
                ("bennu_ip", "10.0.0.1/24"),
                ("bennu_port", "1"),
                ("bennu_writer", w),
            ];
            assert!(e(&bad).contains("bennu_writer"), "{w}");
        }
    }
}
