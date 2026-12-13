//! `remus-guest`: PID 1 of the RAM-only reference guest (`nix/guest.nix`).
//!
//! Configures the network from the kernel command line, then serves the
//! transaction protocol (`acceptance/FORMATS.md`) from a record store in
//! guest RAM. The kernel passes unknown `name=value` boot parameters to init
//! as environment variables; the host generates them in one place
//! (`remus-rig`'s `qemu.rs`), so the guest image carries no addresses.
//!
//! As PID 1, returning panics the kernel; the host runs QEMU with
//! `panic=-1` and `-no-reboot`, so any failure here ends the VM loudly.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};

use remus_wire::Store;

/// Statically linked busybox in the initramfs; only its `ip` applet is used.
const BUSYBOX: &str = "/bin/busybox";
/// The guest's one NIC (virtio-net).
const NIC: &str = "eth0";
/// Printed once the server accepts connections: the host's boot-done signal.
const READY: &str = "remus-guest: listening";

/// Boot configuration, from init's environment.
#[derive(Debug, PartialEq, Eq)]
struct Config {
    /// `remus_ip=A.B.C.D/N`: address of eth0.
    ip: Ipv4Addr,
    prefix: u8,
    /// `remus_port=N`: TCP port of the transaction server.
    port: u16,
    /// `remus_forget_seq=N`: planted bug for the host's negative control.
    /// ACK transaction seq N, then drop it from the store, so the ID query
    /// misses an acknowledged ID. Absent in every honest run.
    forget_seq: Option<u64>,
    /// `remus_writer=PAGES:MS`: a RAM-heavy workload for cut-policy
    /// measurements. A thread writes one byte into each of PAGES pages of
    /// its own buffer every MS milliseconds. Absent: no such thread.
    writer: Option<(usize, u64)>,
    /// `remus_marker=1`: one page of guest RAM written at boot and once
    /// more on the first accepted connection, nothing else
    /// (`remus_wire::marker`), for the rig's dirty-tracking checks.
    marker: bool,
}

fn parse_config(get: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
    let need = |k: &str| get(k).ok_or_else(|| format!("boot parameter {k}= missing"));
    let ip = need("remus_ip")?;
    let (addr, prefix) = ip
        .split_once('/')
        .ok_or_else(|| format!("remus_ip={ip}: want A.B.C.D/N"))?;
    let ip_addr = addr
        .parse()
        .map_err(|e| format!("remus_ip={ip}: address: {e}"))?;
    let prefix: u8 = prefix
        .parse()
        .ok()
        .filter(|p| *p <= 32)
        .ok_or_else(|| format!("remus_ip={ip}: prefix must be 0..=32"))?;
    let port = need("remus_port")?;
    let port = port
        .parse()
        .map_err(|e| format!("remus_port={port}: {e}"))?;
    let forget_seq = match get("remus_forget_seq") {
        None => None,
        Some(s) => Some(
            s.parse()
                .map_err(|e| format!("remus_forget_seq={s}: {e}"))?,
        ),
    };
    let writer = match get("remus_writer") {
        None => None,
        Some(s) => Some(
            parse_writer(&s).ok_or_else(|| format!("remus_writer={s}: want PAGES:MS, both > 0"))?,
        ),
    };
    let marker = match get("remus_marker").as_deref() {
        None => false,
        Some("1") => true,
        Some(s) => return Err(format!("remus_marker={s}: want 1")),
    };
    Ok(Config {
        ip: ip_addr,
        prefix,
        port,
        forget_seq,
        writer,
        marker,
    })
}

fn parse_writer(s: &str) -> Option<(usize, u64)> {
    let (p, ms) = s.split_once(':')?;
    let (p, ms) = (p.parse().ok()?, ms.parse().ok()?);
    (p > 0 && ms > 0).then_some((p, ms))
}

/// Rewrite one byte of each of `pages` pages every `ms` milliseconds,
/// forever. Volatile writes, so the compiler keeps every store.
fn write_pages(pages: usize, ms: u64) {
    const PAGE: usize = 4096;
    let mut buf = vec![0u8; pages * PAGE];
    let mut round: u8 = 0;
    loop {
        round = round.wrapping_add(1);
        for p in 0..pages {
            // SAFETY: p * PAGE < buf.len().
            unsafe { std::ptr::write_volatile(buf.as_mut_ptr().add(p * PAGE), round) };
        }
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// The marker page (`remus_marker=1`): one whole page of its own, never
/// freed, written only through [`MarkerPage::fill`].
struct MarkerPage(*mut u64);

impl MarkerPage {
    fn new() -> MarkerPage {
        use remus_wire::marker::PAGE;
        let layout = std::alloc::Layout::from_size_align(PAGE, PAGE).expect("page layout");
        // SAFETY: non-zero size; checked for null below.
        let p = unsafe { std::alloc::alloc(layout) }.cast::<u64>();
        assert!(!p.is_null(), "marker page allocation failed");
        let m = MarkerPage(p);
        m.fill(remus_wire::marker::BOOT);
        m
    }

    /// Every word of the page to `word`. Volatile, so each store happens.
    fn fill(&self, word: u64) {
        for i in 0..remus_wire::marker::PAGE / 8 {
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
        match remus_wire::serve_one(stream, store) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => {
                eprintln!("remus-guest: connection: {e}");
                return;
            }
        }
        if let Some(seq) = forget {
            let mut s = store.lock().expect("record store mutex poisoned");
            if s.records().last().is_some_and(|r| r.id.seq == seq) {
                let r = s.pop_last().expect("checked non-empty");
                eprintln!("remus-guest: PLANTED BUG: forgot acknowledged {}", r.id);
            }
        }
    }
}

fn run() -> Result<(), String> {
    let c = parse_config(|k| std::env::var(k).ok())?;
    configure_network(&c)?;
    let listen = SocketAddr::from((c.ip, c.port));
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    if let Some(seq) = c.forget_seq {
        eprintln!("remus-guest: PLANTED BUG enabled: will forget seq {seq} after its ACK");
    }
    if let Some((pages, ms)) = c.writer {
        eprintln!("remus-guest: writer: {pages} pages every {ms} ms");
        std::thread::spawn(move || write_pages(pages, ms));
    }
    let mut marker = c.marker.then(|| {
        let m = MarkerPage::new();
        eprintln!("remus-guest: marker page written");
        m
    });
    eprintln!("{READY} {listen}");
    let store = Arc::new(Mutex::new(Store::new()));
    loop {
        let (mut stream, _) = listener
            .accept()
            .map_err(|e| format!("accept on {listen}: {e}"))?;
        if let Some(m) = marker.take() {
            m.fill(remus_wire::marker::HIT);
            eprintln!("remus-guest: marker page hit");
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
            eprintln!("remus-guest: fatal: {e}");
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
        let c = cfg(&[("remus_ip", "10.0.0.100/24"), ("remus_port", "7000")]).unwrap();
        assert_eq!(
            c,
            Config {
                ip: Ipv4Addr::new(10, 0, 0, 100),
                prefix: 24,
                port: 7000,
                forget_seq: None,
                writer: None,
                marker: false
            }
        );
        let c = cfg(&[
            ("remus_ip", "10.0.0.100/24"),
            ("remus_port", "7000"),
            ("remus_forget_seq", "5"),
        ])
        .unwrap();
        assert_eq!(c.forget_seq, Some(5));
        let c = cfg(&[
            ("remus_ip", "10.0.0.100/24"),
            ("remus_port", "7000"),
            ("remus_writer", "1024:10"),
        ])
        .unwrap();
        assert_eq!(c.writer, Some((1024, 10)));
        let c = cfg(&[
            ("remus_ip", "10.0.0.100/24"),
            ("remus_port", "7000"),
            ("remus_marker", "1"),
        ])
        .unwrap();
        assert!(c.marker);
        let bad = [
            ("remus_ip", "10.0.0.1/24"),
            ("remus_port", "1"),
            ("remus_marker", "yes"),
        ];
        assert!(cfg(&bad).unwrap_err().contains("remus_marker"));
    }

    #[test]
    fn rejects_missing_or_bad_parameters() {
        let e = |pairs: &[(&str, &str)]| cfg(pairs).unwrap_err();
        assert!(e(&[("remus_port", "7000")]).contains("remus_ip= missing"));
        assert!(e(&[("remus_ip", "10.0.0.100/24")]).contains("remus_port= missing"));
        assert!(e(&[("remus_ip", "10.0.0.100"), ("remus_port", "1")]).contains("A.B.C.D/N"));
        assert!(e(&[("remus_ip", "10.0.0.100/33"), ("remus_port", "1")]).contains("prefix"));
        assert!(e(&[("remus_ip", "10.0.0/24"), ("remus_port", "1")]).contains("address"));
        assert!(e(&[("remus_ip", "10.0.0.1/24"), ("remus_port", "70000")]).contains("remus_port"));
        let bad_forget = [
            ("remus_ip", "10.0.0.1/24"),
            ("remus_port", "1"),
            ("remus_forget_seq", "x"),
        ];
        assert!(e(&bad_forget).contains("remus_forget_seq"));
        for w in ["1024", "0:10", "1024:0", "x:1"] {
            let bad = [
                ("remus_ip", "10.0.0.1/24"),
                ("remus_port", "1"),
                ("remus_writer", w),
            ];
            assert!(e(&bad).contains("remus_writer"), "{w}");
        }
    }
}
