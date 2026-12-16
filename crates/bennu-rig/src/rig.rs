//! The rig's IO layer: namespaces, links, cuts, netem, guests, captures,
//! kill, rig log. Runs inside the holder (see `holder.rs`), as PID 1 of a
//! private PID namespace, so every process started here dies with the
//! holder and every namespace is freed with its last process. That is the
//! whole teardown: nothing here cleans up on exit.
//!
//! Namespaces are anonymous, each held by one `sleep` process
//! (`unshare --net sleep infinity`) and entered with `nsenter -t PID -n`.
//! Named namespaces (`ip netns add`) were rejected: they need a writable
//! `/run/netns`, which does not exist on NixOS and cannot be mounted over
//! without hiding the rest of `/run`; bind mounts would also outlive a
//! killed holder unless the mount namespace dies with it.
//!
//! A cut is a `tc` drop (clsact, matchall, both directions) on the
//! switch-side port, not `ip link set down`: the port stays up, so the
//! per-link capture on that port still records what the node sends, in
//! front of the cut. A cut node keeps its carrier; the bridge keeps its
//! learned MACs (a link-down would flush them and hide a missing announce).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::Ipv4Addr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bennu_harness::gate::Mark;
use bennu_harness::rig_log::{self, RigEvent};
use bennu_harness::text::now_ns;

use crate::capture::{self, Seen};
use crate::gate;
use crate::gate_io::Gate;
use crate::pcap;
use crate::qemu::{self, Start};
use crate::qmp::Qmp;
use crate::topology::{self as topo, GUEST_IF, GUEST_PORT, NODE_BRIDGE, PREFIX_LEN, Segment};
use crate::vm;

pub type Result<T> = std::result::Result<T, String>;

/// How long to wait for a namespace, a carrier or a capture to come up.
const SETTLE: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(5);
/// Pause before stopping the captures (see `stop_captures`).
const CAPTURE_SETTLE: Duration = Duration::from_millis(100);
/// Bytes kept per captured frame: Ethernet, IPv4 with options, TCP with
/// options or UDP, and the chatter tag fit easily.
const CAPTURE_SNAPLEN: u32 = 256;
/// The emitter capture of a queue-gated node, in its VM directory. Its
/// `maxlen` is [`CAPTURE_SNAPLEN`]: a frame's id hashes the captured bytes,
/// so both sides must cut frames at the same length.
const EMIT_DUMP: &str = "emit.pcap";
/// Kernel capture buffer per link, KiB: room for a burst of checkpoint
/// stream while a loaded host keeps tcpdump off the CPU.
const CAPTURE_BUFFER_KIB: u32 = 32768;
/// Netem queue limit, packets, on shaped links: far above a 4.5 MB batch
/// at MTU 9000 (about 500 frames; GSO frames count once each).
const NETEM_LIMIT_PKTS: u32 = 100_000;
/// From QEMU start to the guest server listening. A boot takes about a
/// second; this only bounds a hung one.
const BOOT_TIMEOUT: Duration = Duration::from_secs(30);
/// Console line prefix the guest prints once it listens (crates/bennu-guest
/// `READY`), followed by its address.
pub(crate) const GUEST_READY: &str = "bennu-guest: listening";

/// What runs the guest on a node.
enum Guest {
    /// A network namespace running `bennu-rig serve`, standing in for a VM.
    StandIn { holder: String, server: Child },
    /// QEMU running the reference guest on a tap in the node bridge, and
    /// its QMP connection once one was needed.
    Vm { qemu: Child, qmp: Option<Qmp> },
    /// A node agent (`node.rs`, process group `pgid`) runs QEMU: the rig
    /// reads its pid from the VM directory's pid file and keeps a QMP
    /// connection per QEMU it started (`(pid, monitor)`).
    Node { pgid: u32, qmp: Option<(u32, Qmp)> },
}

struct Capture {
    /// Link name for a switch-side capture, `<ns>-<ifname>` for another.
    label: String,
    /// Whether it is a switch-side link capture (attributed to a node).
    switch: bool,
    child: Child,
    path: PathBuf,
    stderr: JoinHandle<String>,
}

pub struct Rig {
    out: PathBuf,
    exe: PathBuf,
    holders: BTreeMap<String, Child>,
    guests: BTreeMap<String, Guest>,
    captures: Vec<Capture>,
    commands: File,
    /// `rig.log`, shared with the fence agent's thread.
    rig_log: RigLogFile,
    /// Frames of every stopped capture, by label.
    captured: BTreeMap<String, Vec<pcap::Frame>>,
    /// When `stop_captures` began (every frame before it is captured) and
    /// the switch-side links it captured.
    capture_stop: Option<(u64, Vec<String>)>,
    /// The output gate, once installed (`gate_install`).
    gate: Option<Gate>,
    /// Its log; a second gate (the rejoin's, on the new primary) gets its
    /// own ([`Rig::set_gate_log`]).
    gate_log: PathBuf,
    /// The netlink sockets of the link weather steps change, once opened.
    weather_nl: Option<WeatherLink>,
    /// Nodes whose tap exists (it outlives each QEMU).
    taps: std::collections::BTreeSet<String>,
    /// Links cut and not restored since, and when ([`Rig::cut_for`]).
    cut_since: BTreeMap<String, std::time::Instant>,
}

/// Netlink sockets on both veth ends of one link ([`Rig::weather_ready`]).
struct WeatherLink {
    link: String,
    node: crate::netlink::Rtnl,
    switch: crate::netlink::Rtnl,
}

impl Rig {
    /// Build every namespace, bridge and link of `topology.rs` and start one
    /// capture per link. `out` exists and is empty; the rig writes
    /// `commands.log`, `rig.log` and `capture/` into it.
    pub fn build(out: &Path) -> Result<Rig> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let commands = File::create(out.join("commands.log"))
            .map_err(|e| format!("{}/commands.log: {e}", out.display()))?;
        let rig_log = RigLogFile::create(&out.join("rig.log"))?;
        let mut rig = Rig {
            out: out.to_path_buf(),
            exe,
            holders: BTreeMap::new(),
            cut_since: BTreeMap::new(),
            guests: BTreeMap::new(),
            captures: Vec::new(),
            commands,
            rig_log,
            captured: BTreeMap::new(),
            capture_stop: None,
            gate: None,
            weather_nl: None,
            taps: Default::default(),
            gate_log: out.join("gate.log"),
        };
        for ns in topo::NAMESPACES {
            rig.add_namespace(ns)?;
        }
        for seg in Segment::ALL {
            let br = seg.bridge();
            let mtu = seg.mtu().to_string();
            rig.run(
                topo::SWITCH,
                &["ip", "link", "add", &br, "mtu", &mtu, "type", "bridge"],
            )?;
            let cidr = format!("{}/{PREFIX_LEN}", topo::switch_addr(seg));
            rig.run(topo::SWITCH, &["ip", "addr", "add", &cidr, "dev", &br])?;
            rig.run(topo::SWITCH, &["ip", "link", "set", "dev", &br, "up"])?;
        }
        for node in topo::GUEST_NODES {
            // No snooping: with it the bridge joins 224.0.0.106 (multicast router
            // discovery) and sends IGMP reports out of the uplink, through the
            // output gate if one is installed. The node has no address on the
            // guest segment and must send nothing there.
            rig.run(
                node,
                &[
                    "ip",
                    "link",
                    "add",
                    NODE_BRIDGE,
                    "type",
                    "bridge",
                    "mcast_snooping",
                    "0",
                ],
            )?;
            rig.run(node, &["ip", "link", "set", "dev", NODE_BRIDGE, "up"])?;
        }
        for l in topo::links() {
            rig.add_link(&l)?;
        }
        fs::create_dir(out.join("capture")).map_err(|e| format!("capture dir: {e}"))?;
        for l in topo::links() {
            rig.start_capture(topo::SWITCH, &l.name, &l.name)?;
        }
        Ok(rig)
    }

    pub fn out(&self) -> &Path {
        &self.out
    }

    fn pid(&self, ns: &str) -> Result<u32> {
        self.holders
            .get(ns)
            .map(Child::id)
            .ok_or_else(|| format!("no namespace '{ns}'"))
    }

    fn log_command(&mut self, ns: &str, argv: &[&str]) {
        // The command log is for humans replaying a run; failing to write it
        // must not hide the command's own result, but it must not be silent.
        if let Err(e) = writeln!(self.commands, "{ns}: {}", argv.join(" ")) {
            eprintln!("bennu-rig: warning: commands.log: {e}");
        }
    }

    fn command(&mut self, ns: &str, argv: &[&str]) -> Result<Command> {
        let pid = self.pid(ns)?.to_string();
        let cpus = pin_cpus(ns, |k| std::env::var(k).ok());
        let mut full: Vec<&str> = Vec::with_capacity(argv.len() + 3);
        if let Some(cpus) = &cpus {
            full.extend(["taskset", "-c", cpus.as_str()]);
        }
        full.extend(argv);
        self.log_command(ns, &full);
        let mut c = Command::new("nsenter");
        c.args(["-t", &pid, "-n", "--"]).args(&full);
        Ok(c)
    }

    /// Run `argv` in namespace `ns`; any failure is an error naming both.
    pub fn run(&mut self, ns: &str, argv: &[&str]) -> Result<String> {
        let out = self
            .command(ns, argv)?
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{ns}: {}: {e}", argv.join(" ")))?;
        if !out.status.success() {
            return Err(format!(
                "{ns}: '{}' failed ({}): {}",
                argv.join(" "),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Like [`Rig::run`], with `input` on stdin.
    pub fn run_stdin(&mut self, ns: &str, argv: &[&str], input: &str) -> Result<String> {
        let what = || format!("{ns}: {}", argv.join(" "));
        let mut child = self
            .command(ns, argv)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", what()))?;
        // Dropped once written, so the child sees the end of its input.
        child
            .stdin
            .take()
            .expect("piped")
            .write_all(input.as_bytes())
            .map_err(|e| format!("{}: stdin: {e}", what()))?;
        let out = child
            .wait_with_output()
            .map_err(|e| format!("{}: {e}", what()))?;
        if !out.status.success() {
            return Err(format!(
                "{}: failed ({}): {}\ninput:\n{input}",
                what(),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Start `argv` in `ns` without waiting. stdout/stderr are piped.
    pub fn spawn(&mut self, ns: &str, argv: &[&str]) -> Result<Child> {
        self.command(ns, argv)?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{ns}: {}: {e}", argv.join(" ")))
    }

    /// Like [`Rig::spawn`], but stderr goes to `log`: for long-lived
    /// processes whose stderr nobody drains.
    /// Like [`Rig::spawn_logged`], with stdin piped too: for a process the
    /// scenario talks to (the checkpoint supervisor).
    pub fn spawn_piped(&mut self, ns: &str, argv: &[&str], log: &Path) -> Result<Child> {
        let f = File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
        self.command(ns, argv)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(f)
            .spawn()
            .map_err(|e| format!("{ns}: {}: {e}", argv.join(" ")))
    }

    /// A private tmpfs at `<out>/<name>`, standing in for a node's memory.
    /// It lives in the holder's mount namespace, so it vanishes with the
    /// rig and its contents are never left behind.
    pub fn mount_tmpfs(&mut self, name: &str) -> Result<PathBuf> {
        self.mount_tmpfs_sized(name, "512m")
    }

    /// [`Rig::mount_tmpfs`] with a size limit of `size` (tmpfs syntax, e.g.
    /// `8g`); pages are used only as written.
    pub fn mount_tmpfs_sized(&mut self, name: &str, size: &str) -> Result<PathBuf> {
        let opts = format!("size={size},mode=0700");
        let dir = self.out.join(name);
        fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let d = dir.to_string_lossy().into_owned();
        let argv = ["mount", "-t", "tmpfs", "-o", &opts, "tmpfs", &d];
        self.log_command("rig", &argv);
        let out = Command::new(argv[0])
            .args(&argv[1..])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{}: {e}", argv.join(" ")))?;
        if !out.status.success() {
            return Err(format!(
                "'{}' failed ({}): {}",
                argv.join(" "),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(dir)
    }

    pub fn spawn_logged(&mut self, ns: &str, argv: &[&str], log: &Path) -> Result<Child> {
        let f = File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
        self.command(ns, argv)?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(f)
            .spawn()
            .map_err(|e| format!("{ns}: {}: {e}", argv.join(" ")))
    }

    fn add_namespace(&mut self, ns: &str) -> Result<()> {
        if self.holders.contains_key(ns) {
            return Err(format!("namespace '{ns}' exists"));
        }
        let child = Command::new("unshare")
            .args(["--net", "--", "sleep", "infinity"])
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| format!("namespace '{ns}': unshare: {e}"))?;
        let pid = child.id();
        self.holders.insert(ns.to_string(), child);
        // Until unshare(2) ran, PID is still in our namespace, and a link
        // moved "into" it would land here.
        let ours = fs::read_link("/proc/self/ns/net").map_err(|e| format!("own netns: {e}"))?;
        wait_until(&format!("namespace '{ns}' (pid {pid}) to unshare"), || {
            Ok(fs::read_link(format!("/proc/{pid}/ns/net")).is_ok_and(|theirs| theirs != ours))
        })?;
        // IPv6 off: no router solicitations, DAD or MLD frames muddying
        // the captures, and no frames from a guest unless it sends them.
        self.run(
            ns,
            &[
                "sysctl",
                "-qw",
                "net.ipv6.conf.all.disable_ipv6=1",
                "net.ipv6.conf.default.disable_ipv6=1",
                // Answer every datagram to a closed port: the client's ICMP
                // replies to guest chatter are the evidence that a node's
                // frames got through (or not), so they must not be thinned.
                "net.ipv4.icmp_ratelimit=0",
            ],
        )?;
        self.run(ns, &["ip", "link", "set", "dev", "lo", "up"])?;
        Ok(())
    }

    fn remove_namespace(&mut self, ns: &str) -> Result<()> {
        let mut child = self
            .holders
            .remove(ns)
            .ok_or_else(|| format!("no namespace '{ns}'"))?;
        kill_and_reap(&mut child, &format!("namespace '{ns}' holder"))
    }

    fn add_link(&mut self, l: &topo::Link) -> Result<()> {
        let node_pid = self.pid(l.node)?.to_string();
        let mtu = l.segment.mtu().to_string();
        let seg = l.segment.name();
        self.run(
            topo::SWITCH,
            &[
                "ip", "link", "add", &l.name, "mtu", &mtu, "type", "veth", "peer", "name", seg,
                "mtu", &mtu, "netns", &node_pid,
            ],
        )?;
        let br = l.segment.bridge();
        self.run(
            topo::SWITCH,
            &["ip", "link", "set", "dev", &l.name, "master", &br],
        )?;
        self.run(topo::SWITCH, &["ip", "link", "set", "dev", &l.name, "up"])?;
        match l.addr {
            Some(a) => {
                let cidr = format!("{a}/{PREFIX_LEN}");
                self.run(l.node, &["ip", "addr", "add", &cidr, "dev", seg])?;
            }
            None => {
                self.run(
                    l.node,
                    &["ip", "link", "set", "dev", seg, "master", NODE_BRIDGE],
                )?;
            }
        }
        self.run(l.node, &["ip", "link", "set", "dev", seg, "up"])?;
        Ok(())
    }

    /// Wait until `ifname` in `ns` has carrier (both veth ends up).
    fn wait_carrier(&mut self, ns: &str, ifname: &str) -> Result<()> {
        let deadline = Instant::now() + SETTLE;
        loop {
            let s = self.run(ns, &["ip", "-o", "link", "show", "dev", ifname])?;
            if s.contains("LOWER_UP") {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "{ns}: {ifname} has no carrier after {SETTLE:?}: {s}"
                ));
            }
            thread::sleep(POLL);
        }
    }

    // ---- captures -------------------------------------------------------

    /// Capture frames entering `ifname` in `ns` into `capture/<label>.pcap`.
    fn start_capture(&mut self, ns: &str, ifname: &str, label: &str) -> Result<()> {
        let path = self.out.join("capture").join(format!("{label}.pcap"));
        let p = path.to_string_lossy().into_owned();
        // -Q in on the switch-side port: frames the node sent toward the
        // switch, captured before the cut's tc ingress drop.
        // --immediate-mode: without it, TPACKET_V3 hands frames over in
        // blocks (1 s timeout) and frames of an unfinished block are lost
        // when tcpdump stops.
        // -s: the summary reads only headers and the short chatter tag; a
        // migration's stream (~1 Gbit/s on the replication link) captured
        // in full overran tcpdump and dropped frames. -B (KiB) gives the
        // ring room for such a burst.
        let snaplen = CAPTURE_SNAPLEN.to_string();
        let buffer = CAPTURE_BUFFER_KIB.to_string();
        let mut child = self.spawn(
            ns,
            &[
                "tcpdump",
                "-i",
                ifname,
                "-Q",
                "in",
                "-n",
                "-s",
                &snaplen,
                "-B",
                &buffer,
                "-U",
                "--immediate-mode",
                "--time-stamp-precision",
                "nano",
                "-w",
                &p,
            ],
        )?;
        let stderr = child.stderr.take().expect("piped");
        let mut lines = BufReader::new(stderr).lines();
        // tcpdump says "listening on" once the socket is bound; frames before
        // that are not captured, so nothing may start earlier.
        let mut head = String::new();
        loop {
            match lines.next() {
                Some(Ok(l)) => {
                    let ready = l.contains("listening on");
                    head.push_str(&l);
                    head.push('\n');
                    if ready {
                        break;
                    }
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("capture on {label}: tcpdump exited: {head}"));
                }
            }
        }
        let stderr = thread::spawn(move || {
            let mut rest = head;
            for l in lines.map_while(|l| l.ok()) {
                rest.push_str(&l);
                rest.push('\n');
            }
            rest
        });
        self.captures.push(Capture {
            label: label.to_string(),
            switch: ns == topo::SWITCH,
            child,
            path,
            stderr,
        });
        Ok(())
    }

    /// Stop every capture, check none dropped frames, and attribute them.
    /// Also writes `capture/summary`. Call once, at the end of a run.
    pub fn stop_captures(&mut self) -> Result<Vec<Seen>> {
        let until = now_ns();
        // On SIGTERM tcpdump stops reading; frames still in the kernel ring
        // are lost without showing up in its drop counter. Give the ring a
        // moment to empty first.
        thread::sleep(CAPTURE_SETTLE);
        let mut per_link = Vec::new();
        for mut c in std::mem::take(&mut self.captures) {
            // SIGTERM, not SIGKILL: tcpdump then writes out what it read and
            // reports its drop counters.
            let pid = c.child.id().to_string();
            let st = Command::new("kill")
                .args(["-TERM", &pid])
                .status()
                .map_err(|e| format!("kill -TERM {pid}: {e}"))?;
            if !st.success() {
                return Err(format!("capture on {}: kill -TERM {pid}: {st}", c.label));
            }
            let st = c.child.wait().map_err(|e| format!("tcpdump wait: {e}"))?;
            let stderr = c.stderr.join().unwrap_or_default();
            if !st.success() {
                return Err(format!("capture on {}: tcpdump {st}: {stderr}", c.label));
            }
            check_no_drops(&c.label, &stderr)?;
            let bytes = fs::read(&c.path).map_err(|e| format!("{}: {e}", c.path.display()))?;
            let frames = pcap::parse(&bytes).map_err(|e| format!("{}: {e}", c.path.display()))?;
            if c.switch {
                per_link.push((c.label.clone(), frames.clone()));
            }
            self.captured.insert(c.label, frames);
        }
        let links = per_link.iter().map(|(l, _)| l.clone()).collect();
        self.capture_stop = Some((until, links));
        let seen = capture::attribute(&per_link, topo::node_of)?;
        write_new(
            &self.out.join("capture/summary"),
            &capture::render_summary(&seen, topo::GUEST_MAC),
        )?;
        Ok(seen)
    }

    // ---- links ----------------------------------------------------------

    pub fn cut(&mut self, link: &str) -> Result<u64> {
        self.cut_all(&[link.to_string()])
    }

    /// Cut every link in `links` with one `tc -batch` (one process, so a
    /// loaded host delays the whole cut once rather than once per tc
    /// command), then log a `link-down` for each. Returns the last stamp.
    pub fn cut_all(&mut self, links: &[String]) -> Result<u64> {
        self.cut_links(links, None)
    }

    /// Cut `link` as the fault of a fence run, triggered by client ack
    /// `after_ack` (`link-down <link> after-ack <seq>`).
    pub fn cut_on_ack(&mut self, link: &str, after_ack: u64) -> Result<u64> {
        self.cut_links(&[link.to_string()], Some(after_ack))
    }

    /// Pull `link`'s cable (TASK-0132): its node-side end set down, so the
    /// node sees its carrier gone (a switch-side `tc` cut leaves it up),
    /// then the switch port cut as [`Rig::cut_on_ack`] cuts it, which
    /// stamps the `link-down` (carrying `after_ack`, if any). The switch
    /// end stays up, so its capture runs on.
    pub fn unplug(&mut self, link: &str, after_ack: Option<u64>) -> Result<u64> {
        let l = topo::link(link).ok_or_else(|| format!("unplug: unknown link '{link}'"))?;
        self.run(
            l.node,
            &["ip", "link", "set", "dev", l.segment.name(), "down"],
        )?;
        self.cut_links(&[link.to_string()], after_ack)
    }

    /// `link-down` is stamped after `tc` returned, so the logged cut window
    /// starts no earlier than the real one (FORMATS.md "Rig log").
    fn cut_links(&mut self, links: &[String], after_ack: Option<u64>) -> Result<u64> {
        for l in links {
            topo::link(l).ok_or_else(|| format!("cut: unknown link '{l}'"))?;
        }
        self.run_stdin(topo::SWITCH, &["tc", "-batch", "-"], &cut_batch(links))?;
        for l in links {
            self.cut_since.insert(l.clone(), std::time::Instant::now());
        }
        let mut last = 0;
        for (i, l) in links.iter().enumerate() {
            last = self.event(|t| RigEvent::LinkDown {
                t,
                link: l.clone(),
                // One trigger line per run (FORMATS.md `one-trigger`): the first.
                after_ack: after_ack.filter(|_| i == 0),
            })?;
        }
        Ok(last)
    }

    /// Cut every link in `links` in one batch as the fault of a fence run
    /// triggered by client ack `after_ack`: the first `link-down` carries it.
    pub fn cut_all_on_ack(&mut self, links: &[String], after_ack: u64) -> Result<u64> {
        self.cut_links(links, Some(after_ack))
    }

    /// PoC-J (`journal.rs`): a journal link to the standby, not bridged
    /// (`standby-jrn` in the switch, `jrn` in the standby), and a mirror
    /// of every frame the client sends into it (`tc mirred` on the
    /// client's switch port, ingress). The client's port is never cut, so
    /// its clsact is free for this. Not a topology link: nothing is
    /// captured or cut on it, and the guest's own traffic never uses it.
    pub fn start_journal_mirror(&mut self) -> Result<()> {
        let (sw, node) = (crate::journal::SWITCH_END, crate::journal::LINK);
        let pid = self.pid(topo::STANDBY)?.to_string();
        self.run(
            topo::SWITCH,
            &[
                "ip", "link", "add", sw, "type", "veth", "peer", "name", node, "netns", &pid,
            ],
        )?;
        self.run(topo::SWITCH, &["ip", "link", "set", "dev", sw, "up"])?;
        self.run(
            topo::STANDBY,
            &["ip", "link", "set", "dev", node, "promisc", "on", "up"],
        )?;
        self.run_stdin(
            topo::SWITCH,
            &["tc", "-batch", "-"],
            &format!(
                "qdisc replace dev client-up clsact\n\
                 filter add dev client-up ingress matchall action mirred egress mirror dev {sw}\n"
            ),
        )?;
        self.wait_carrier(topo::STANDBY, node)?;
        self.event(|t| RigEvent::Note {
            t,
            text: format!("journal: client-up ingress mirrored to {sw} ({node} on the standby)"),
        })
        .map(drop)
    }

    /// A control run: the client's TCP `rto_min` lowered to
    /// `ms` on its one route (the guest segment), before it connects.
    pub fn client_rto_min(&mut self, ms: u32) -> Result<()> {
        let net = u32::from(topo::CLIENT_IP) & (u32::MAX << (32 - u32::from(PREFIX_LEN)));
        let cidr = format!("{}/{PREFIX_LEN}", Ipv4Addr::from(net));
        let (src, rto) = (topo::CLIENT_IP.to_string(), format!("{ms}ms"));
        let up = Segment::Up.name();
        self.run(
            topo::CLIENT,
            &[
                "ip", "route", "replace", &cidr, "dev", up, "proto", "kernel", "scope", "link",
                "src", &src, "rto_min", &rto,
            ],
        )?;
        let routes = self.run(topo::CLIENT, &["ip", "route", "show"])?;
        if !routes.contains(&format!("rto_min lock {rto}"))
            && !routes.contains(&format!("rto_min {rto}"))
        {
            return Err(format!("client route without rto_min {rto}: {routes}"));
        }
        self.event(|t| RigEvent::Note {
            t,
            text: format!(
                "client rto_min {rto}: {}",
                routes.trim().replace('\n', "; ")
            ),
        })
        .map(drop)
    }

    /// Fence `node` by cutting its switch ports; the node keeps running.
    /// `fence` is logged once the cut took effect. Returns its stamp.
    pub fn fence_node(&mut self, node: &str) -> Result<u64> {
        self.cut_all(&topo::links_of(node))?;
        self.event(|t| RigEvent::Fence {
            t,
            node: node.to_string(),
        })
    }

    /// `link-up` is stamped before the link carries traffic again, so the
    /// logged cut window ends no later than the real one: a frame counted
    /// dropped by the checker was dropped.
    pub fn restore(&mut self, link: &str) -> Result<u64> {
        topo::link(link).ok_or_else(|| format!("restore: unknown link '{link}'"))?;
        let t = self.event(|t| RigEvent::LinkUp {
            t,
            link: link.to_string(),
        })?;
        self.run(topo::SWITCH, &["tc", "qdisc", "del", "dev", link, "clsact"])?;
        self.cut_since.remove(link);
        Ok(t)
    }

    /// How long `link` has been cut; `None` while it is up.
    pub fn cut_for(&self, link: &str) -> Option<std::time::Duration> {
        self.cut_since.get(link).map(|t| t.elapsed())
    }

    /// Delay both directions of `link` (netem shapes egress only, so it is
    /// set on both veth ends). `delay_us == 0` removes the shaping.
    pub fn netem(&mut self, link: &str, delay_us: u64) -> Result<()> {
        let l = topo::link(link).ok_or_else(|| format!("netem: unknown link '{link}'"))?;
        let ends = [
            (topo::SWITCH, link.to_string()),
            (l.node, l.segment.name().to_string()),
        ];
        for (ns, dev) in ends {
            if delay_us == 0 {
                self.run(ns, &["tc", "qdisc", "del", "dev", &dev, "root"])?;
            } else {
                let d = format!("{delay_us}us");
                self.run(
                    ns,
                    &[
                        "tc", "qdisc", "replace", "dev", &dev, "root", "netem", "delay", &d,
                    ],
                )?;
            }
        }
        Ok(())
    }

    /// Shape both directions of `link` as `n` says (netem on both veth
    /// ends: delay each way, and a rate cap), logged as a rig note. The
    /// queue limit leaves room for a whole batch: netem's default of 1000
    /// packets would drop (not delay) a burst. A frame queued on the
    /// switch-side end is past that port's cut filter; one queued on the
    /// node-side end meets the cut when it leaves. Heartbeats
    /// ([`topo::HEARTBEAT_PORT`]) get their own band ([`shape_batch`]):
    /// delayed as the link, never queued behind a batch (TASK-0104).
    pub fn shape(&mut self, link: &str, n: crate::schedule::Netem) -> Result<()> {
        let l = topo::link(link).ok_or_else(|| format!("shape: unknown link '{link}'"))?;
        for (ns, dev) in [
            (topo::SWITCH, link.to_string()),
            (l.node, l.segment.name().to_string()),
        ] {
            self.run_stdin(ns, &["tc", "-batch", "-"], &shape_batch(&dev, n))?;
        }
        let text = format!(
            "shape {link}: on both ends, netem {}; heartbeats in their own band, netem {}",
            netem_args(n.delay_us, n.rate_mbit),
            netem_args(n.delay_us, None)
        );
        self.event(|t| RigEvent::Note { t, text }).map(drop)
    }

    /// Open the netlink sockets that weather steps on `link` use: one in
    /// the node's namespace, one in the switch's (both veth ends). Once
    /// per run, before the first step, so a step costs no spawn.
    pub fn weather_ready(&mut self, link: &str) -> Result<()> {
        let l = topo::link(link).ok_or_else(|| format!("weather: unknown link '{link}'"))?;
        let node = crate::netlink::Rtnl::open_in(self.pid(l.node)?, l.segment.name())
            .map_err(|e| format!("weather {link}, {} end: {e}", l.node))?;
        let switch = crate::netlink::Rtnl::open_in(self.pid(topo::SWITCH)?, link)
            .map_err(|e| format!("weather {link}, switch end: {e}"))?;
        self.weather_nl = Some(WeatherLink {
            link: link.to_string(),
            node,
            switch,
        });
        Ok(())
    }

    /// Apply one weather step to `link` (TASK-0128): change both netem
    /// bands that [`Rig::shape`] installed (it must have run), the
    /// heartbeat band without the step's rate, over netlink
    /// ([`Rig::weather_ready`]): one datagram per end, both bands in it,
    /// the node's end first. The kernel applies a change inside `send`, so
    /// the step took effect between the two stamps (TASK-0153). Logged:
    /// `weather <link> <label>` stamped after, carrying `after_ack` if it
    /// is the fault, and a note `weather-step <label> before-t <t>
    /// apply-us <us>`. Returns the `weather` line's stamp.
    pub fn weather(
        &mut self,
        link: &str,
        step: &crate::weather::Step,
        after_ack: Option<u64>,
    ) -> Result<u64> {
        if self.weather_nl.as_ref().is_none_or(|w| w.link != link) {
            self.weather_ready(link)?;
        }
        let hb = if step.data_only {
            String::new()
        } else {
            crate::weather::heartbeat_band(&step.netem)
        };
        let (hb, data) = (crate::netem::parse(&hb)?, crate::netem::parse(&step.netem)?);
        let bands = [
            (
                crate::netem::handle(1, 1),
                crate::netem::handle(0x10, 0),
                hb,
            ),
            (
                crate::netem::handle(1, 2),
                crate::netem::handle(0x20, 0),
                data,
            ),
        ];
        let w = self.weather_nl.as_mut().expect("opened above");
        let before = now_ns();
        w.node
            .netem(&bands, NETEM_LIMIT_PKTS)
            .map_err(|e| format!("weather {link} {}: node end: {e}", step.label))?;
        if step.ends == crate::weather::Ends::Both {
            w.switch
                .netem(&bands, NETEM_LIMIT_PKTS)
                .map_err(|e| format!("weather {link} {}: switch end: {e}", step.label))?;
        }
        let t = self.event(|t| RigEvent::Weather {
            t,
            link: link.to_string(),
            label: step.label.clone(),
            after_ack,
        })?;
        let text = crate::weather::render_step_note(&step.label, before, t);
        self.event(|t| RigEvent::Note { t, text })?;
        Ok(t)
    }

    /// Delay only what `link` carries away from its node: netem on the
    /// node-side end, so a frame still queued there when the link is cut
    /// meets the cut at the switch port and is dropped (in flight from a
    /// node that dies with it). Logged as a rig note.
    pub fn delay_from_node(&mut self, link: &str, delay_us: u64) -> Result<()> {
        let l = topo::link(link).ok_or_else(|| format!("delay: unknown link '{link}'"))?;
        let (d, limit) = (format!("{delay_us}us"), NETEM_LIMIT_PKTS.to_string());
        self.run(
            l.node,
            &[
                "tc",
                "qdisc",
                "replace",
                "dev",
                l.segment.name(),
                "root",
                "netem",
                "delay",
                &d,
                "limit",
                &limit,
            ],
        )?;
        let text = format!("delay {link} from {} {delay_us} us", l.node);
        self.event(|t| RigEvent::Note { t, text }).map(drop)
    }

    /// Hold what `link` carries toward its node until
    /// [`Rig::release_toward_node`]: `sch_plug` on the switch-side port,
    /// whose egress is the node's ingress. A frame already in the hold is
    /// past the port's cut filter (clsact egress runs before the root
    /// qdisc), so a later cut does not stop it: it is in flight. Bare TCP
    /// acks pass ([`hold_toward_batch`]). The rig releases it, not a
    /// timer, so the release can be ordered after what must come first.
    pub fn hold_toward_node(&mut self, link: &str) -> Result<()> {
        topo::link(link).ok_or_else(|| format!("hold: unknown link '{link}'"))?;
        self.run_stdin(
            topo::SWITCH,
            &["tc", "-batch", "-"],
            &hold_toward_batch(link),
        )?;
        let text = format!("hold {link} toward its node (acks in flight)");
        self.event(|t| RigEvent::Note { t, text }).map(drop)
    }

    /// Let out what [`Rig::hold_toward_node`] held on `link`, and pass
    /// whatever follows.
    pub fn release_toward_node(&mut self, link: &str) -> Result<()> {
        self.run(
            topo::SWITCH,
            &[
                "tc",
                "qdisc",
                "change",
                "dev",
                link,
                "parent",
                "1:2",
                "handle",
                HOLD_HANDLE,
                "plug",
                "release_indefinite",
            ],
        )?;
        let text = format!("release {link} toward its node");
        self.event(|t| RigEvent::Note { t, text }).map(drop)
    }

    // ---- guests ---------------------------------------------------------

    /// Attach a guest stand-in to `node`'s bridge: its own namespace with
    /// `ip`/`mac`, running the transaction server (`bennu-rig serve`). With
    /// `chatter`, the guest also sends a UDP datagram naming `node` to the
    /// client every few ms. The guest sends no announce of its own; see
    /// [`Rig::announce`].
    pub fn place_guest(
        &mut self,
        node: &str,
        ip: Ipv4Addr,
        mac: [u8; 6],
        chatter: bool,
    ) -> Result<()> {
        if self.guests.contains_key(node) {
            return Err(format!("{node} already runs a guest"));
        }
        let holder = format!("guest-{node}");
        self.add_namespace(&holder)?;
        let gpid = self.pid(&holder)?.to_string();
        self.run(
            node,
            &[
                "ip", "link", "add", GUEST_PORT, "type", "veth", "peer", "name", GUEST_IF, "netns",
                &gpid,
            ],
        )?;
        self.run(
            node,
            &[
                "ip",
                "link",
                "set",
                "dev",
                GUEST_PORT,
                "master",
                NODE_BRIDGE,
            ],
        )?;
        self.run(node, &["ip", "link", "set", "dev", GUEST_PORT, "up"])?;
        let m = topo::fmt_mac(mac);
        let cidr = format!("{ip}/{PREFIX_LEN}");
        self.run(
            &holder,
            &["ip", "link", "set", "dev", GUEST_IF, "address", &m],
        )?;
        self.run(&holder, &["ip", "addr", "add", &cidr, "dev", GUEST_IF])?;
        self.run(&holder, &["ip", "link", "set", "dev", GUEST_IF, "up"])?;
        self.wait_carrier(&holder, GUEST_IF)?;
        let listen = format!("{ip}:{}", topo::GUEST_PORT_TCP);
        let exe = self.exe.to_string_lossy().into_owned();
        let mut argv = vec![exe.as_str(), "serve", "--listen", &listen];
        let chatter_to = format!("{}:{}", topo::CLIENT_IP, topo::CHATTER_PORT);
        if chatter {
            argv.extend(["--chatter", &chatter_to, "--tag", node]);
        }
        let log = self.out.join(format!("{holder}.stderr"));
        let mut server = self.spawn_logged(&holder, &argv, &log)?;
        let mut first = String::new();
        BufReader::new(server.stdout.take().expect("piped"))
            .read_line(&mut first)
            .map_err(|e| format!("guest on {node}: {e}"))?;
        if !first.starts_with("listening") {
            let _ = server.kill();
            let _ = server.wait();
            let err = fs::read_to_string(&log).unwrap_or_default();
            return Err(format!("guest on {node} did not start: {first}{err}"));
        }
        self.guests
            .insert(node.to_string(), Guest::StandIn { holder, server });
        Ok(())
    }

    /// Gratuitous ARP from the guest on `node`, so the switch relearns which
    /// port the guest's MAC is behind (a VM uses QEMU's announce-self instead).
    pub fn announce(&mut self, node: &str) -> Result<()> {
        let holder = match self.guests.get(node) {
            Some(Guest::StandIn { holder, .. }) => holder.clone(),
            Some(Guest::Vm { .. } | Guest::Node { .. }) => {
                return Err(format!(
                    "announce: {node} runs a VM; it announces itself after a migration (QEMU announce-self, migration parameters announce-*)"
                ));
            }
            None => return Err(format!("announce: no guest on {node}")),
        };
        let ip = guest_ip(&self.run(
            &holder,
            &["ip", "-o", "-4", "addr", "show", "dev", GUEST_IF],
        )?)?;
        self.run(
            &holder,
            &["arping", "-q", "-U", "-c", "1", "-I", GUEST_IF, &ip],
        )?;
        Ok(())
    }

    /// Detach the guest on `node` from the node bridge: its NIC (the
    /// node-side veth, standing in for QEMU's tap) disappears. Done before
    /// the SIGKILL, because the stand-in's TCP/IP stack is the guest
    /// namespace's kernel, which outlives the process and would keep
    /// sending FINs and retransmits that a killed QEMU never sends.
    fn detach_guest(&mut self, node: &str) -> Result<()> {
        match self.guests.get(node) {
            None => return Err(format!("no guest on {node}")),
            // A killed QEMU sends nothing more by itself; its tap stays, so
            // anything it did send is still captured after the kill.
            Some(Guest::Vm { .. } | Guest::Node { .. }) => return Ok(()),
            Some(Guest::StandIn { .. }) => {}
        }
        self.run(node, &["ip", "link", "del", "dev", GUEST_PORT])?;
        Ok(())
    }

    /// SIGKILL the detached guest's process, reap it, drop its namespace.
    /// Returns when the process was reaped.
    fn reap_guest(&mut self, node: &str) -> Result<u64> {
        match self.guests.remove(node) {
            None => Err(format!("no guest on {node}")),
            Some(Guest::StandIn {
                holder, mut server, ..
            }) => {
                kill_and_reap(&mut server, &format!("guest server on {node}"))?;
                let dead_t = now_ns();
                self.remove_namespace(&holder)?;
                Ok(dead_t)
            }
            Some(Guest::Vm { mut qemu, .. }) => {
                kill_and_reap(&mut qemu, &format!("QEMU on {node}"))?;
                Ok(now_ns())
            }
            Some(Guest::Node { pgid, .. }) => {
                // Power off: the agent, QEMU and the role's process at once.
                let qemu = self.node_qemu_pid(node).ok();
                signal_group(pgid, "KILL")?;
                // QEMU and the role's process, orphaned by the agent's death, are
                // this process's to reap (the agent is the caller's child).
                let roles = fs::read_to_string(self.out.join(crate::node::log_name(node)))
                    .unwrap_or_default();
                let role =
                    roles
                        .lines()
                        .rev()
                        .find_map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
                            [_, "supervisor" | "receiver", "pid", p] => p.parse::<u32>().ok(),
                            _ => None,
                        });
                for (pid, what) in [(qemu, "QEMU"), (role, "role process")] {
                    if let Some(pid) = pid {
                        reap_orphan(pid, &format!("{what} on {node}"))?;
                    }
                }
                Ok(now_ns())
            }
        }
    }

    /// Stop the guest on `node` (detach, SIGKILL). Returns when its process
    /// was reaped.
    pub fn remove_guest(&mut self, node: &str) -> Result<u64> {
        self.detach_guest(node)?;
        self.reap_guest(node)
    }

    /// Boot the reference guest under KVM on `node` ([`Rig::start_vm`]) and
    /// return once its server listens ([`Rig::wait_listening`]), with the
    /// time from QEMU's start that took.
    pub fn boot_vm(
        &mut self,
        node: &str,
        ip: Ipv4Addr,
        mac: [u8; 6],
        knobs: qemu::Knobs,
        ram: Option<&Path>,
    ) -> Result<Duration> {
        let t0 = self.start_vm(node, ip, mac, knobs, Start::Boot, ram, false)?;
        self.wait_booted(node, ip, knobs, t0)
    }

    /// Wait until the guest on `node` (a VM, or a node agent's) listens
    /// on `ip` with the vCPUs `knobs` asks for; the time since `t0`.
    pub fn wait_booted(
        &mut self,
        node: &str,
        ip: Ipv4Addr,
        knobs: qemu::Knobs,
        t0: Instant,
    ) -> Result<Duration> {
        let d = self.wait_listening(node, ip, t0)?;
        let console = self.vm_dir(node).join(qemu::CONSOLE);
        let text =
            fs::read_to_string(&console).map_err(|e| format!("{}: {e}", console.display()))?;
        let want = knobs.machine.vcpus;
        match guest_cpus(&text) {
            Some(n) if n == want => Ok(d),
            seen => Err(format!(
                "VM on {node}: asked for {want} vCPU(s), the guest reports {seen:?} \
                 ('bennu-guest: cpus' in {}; several vCPUs need the SMP guest, `just guest-smp`)",
                console.display()
            )),
        }
    }

    /// Start a migration target on `node` (`-S -incoming defer`) with the same
    /// command line [`Rig::boot_vm`] gives the source, and return once its
    /// QMP monitor answers. The target never prints the ready line; it
    /// waits for `migrate-incoming` (see [`Rig::qmp`]).
    pub fn start_incoming(
        &mut self,
        node: &str,
        ip: Ipv4Addr,
        mac: [u8; 6],
        knobs: qemu::Knobs,
        ram: Option<&Path>,
    ) -> Result<()> {
        self.start_vm(node, ip, mac, knobs, Start::Incoming, ram, false)?;
        self.qmp(node, r#"{"execute": "query-status"}"#).map(drop)
    }

    /// A second QEMU on `node`, whose first one is gone ([`Rig::remove_guest`]):
    /// a migration target as [`Rig::start_incoming`] on the shared RAM file
    /// `ram`, which is kept as it is if it exists (a rejoin keeps the old
    /// primary's RAM). The first QEMU's directory moves to `vm-<node>-old`
    /// (`-old2`, `-old3`, ... for later ones).
    pub fn restart_incoming(
        &mut self,
        node: &str,
        ip: Ipv4Addr,
        mac: [u8; 6],
        knobs: qemu::Knobs,
        ram: &Path,
    ) -> Result<()> {
        let dir = self.vm_dir(node);
        let old = (1..)
            .map(|n| match n {
                1 => self.out.join(format!("vm-{node}-old")),
                n => self.out.join(format!("vm-{node}-old{n}")),
            })
            .find(|p| !p.exists())
            .expect("an unused name");
        fs::rename(&dir, &old)
            .map_err(|e| format!("{} -> {}: {e}", dir.display(), old.display()))?;
        self.start_vm(node, ip, mac, knobs, Start::Incoming, Some(ram), true)?;
        self.qmp(node, r#"{"execute": "query-status"}"#).map(drop)
    }

    fn vm_dir(&self, node: &str) -> PathBuf {
        self.out.join(format!("vm-{node}"))
    }

    /// The PID of `node`'s QEMU, as this process (its ancestor) sees it.
    pub fn qemu_pid(&self, node: &str) -> Result<u32> {
        match self.guests.get(node) {
            Some(Guest::Vm { qemu, .. }) => Ok(qemu.id()),
            Some(Guest::Node { .. }) => self.node_qemu_pid(node),
            _ => Err(format!("qemu_pid: no VM on {node}")),
        }
    }

    /// Start the node agent on `node` (`bennu-rig node --config FILE`, in
    /// its own process group, stdin and stdout piped: its role's process
    /// talks there, stderr to `stderr`). The rig adds the node's tap the
    /// first time and writes the run's `qemu` and `guest` identity files;
    /// the agent starts QEMU in `vm-<node>/`. Returns at once.
    pub fn start_node(&mut self, node: &str, config: &Path, stderr: &Path) -> Result<Child> {
        if self.guests.contains_key(node) {
            return Err(format!("{node} already runs a guest"));
        }
        let bin = vm::qemu_bin()?;
        for (name, text) in [
            ("qemu", vm::qemu_identity(&bin)?),
            ("guest", vm::guest()?.identity()?),
        ] {
            let p = self.out.join(name);
            if !p.exists() {
                write_new(&p, &text)?;
            }
        }
        if self.taps.insert(node.to_string()) {
            self.add_tap(node)?;
        }
        let exe = self.exe.to_string_lossy().into_owned();
        let cfg = config.to_string_lossy().into_owned();
        let f = File::create(stderr).map_err(|e| format!("{}: {e}", stderr.display()))?;
        let child = self
            .command(node, &[&exe, "node", "--config", &cfg])?
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(f)
            .spawn()
            .map_err(|e| format!("{node}: node agent: {e}"))?;
        self.guests.insert(
            node.to_string(),
            Guest::Node {
                pgid: child.id(),
                qmp: None,
            },
        );
        Ok(child)
    }

    /// The QEMU command line a node agent runs for the reference guest
    /// (`ip`, `mac`, `knobs`) on the shared RAM file `qemu::RAM_FILE` in
    /// its VM directory: what [`Rig::boot_vm`] runs, plus `filter-dump`
    /// recording every guest frame before the output gate (the gate
    /// oracle's emitter capture, [`Rig::emit_dump`]). The agent adds the
    /// gate itself.
    pub fn node_qemu_args(
        &self,
        ip: Ipv4Addr,
        mac: [u8; 6],
        knobs: qemu::Knobs,
    ) -> Result<Vec<String>> {
        let bin = vm::qemu_bin()?;
        let bin = fs::canonicalize(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
        let spec = qemu::Vm {
            ip,
            prefix: PREFIX_LEN,
            port: topo::GUEST_PORT_TCP,
            mac,
            forget_seq: knobs.forget_seq,
            writer: knobs.writer,
            kv: knobs.kv,
            marker: knobs.marker,
            udp: knobs.udp,
            bench: knobs.bench,
        };
        let mut argv = vec![bin.to_string_lossy().into_owned()];
        argv.extend(qemu::guest_args(
            &vm::guest()?.image(),
            &spec,
            &knobs.machine,
            Start::Boot,
            qemu::Ram::SharedFile,
        )?);
        argv.extend([
            "-object".to_string(),
            format!(
                "filter-dump,id=bennu-emit,netdev=net0,queue=rx,file={EMIT_DUMP},\
                 maxlen={CAPTURE_SNAPLEN},x-host-clock=on"
            ),
        ]);
        Ok(argv)
    }

    /// The QEMU of `node`'s agent, from its pid file.
    fn node_qemu_pid(&self, node: &str) -> Result<u32> {
        let p = self.vm_dir(node).join(crate::node::PIDFILE);
        let t = fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        t.trim()
            .parse()
            .map_err(|e| format!("{}: '{}': {e}", p.display(), t.trim()))
    }

    /// [`Rig::qmp`] on a node agent's QEMU: a new connection whenever the
    /// pid file names another QEMU than the last one.
    fn node_qmp(&mut self, node: &str, cmd: &str) -> Result<String> {
        let dir = self.vm_dir(node);
        let what = format!("QEMU on {node}");
        let deadline = Instant::now() + SETTLE;
        let pid = loop {
            match self.node_qemu_pid(node) {
                Ok(p) if alive(p) => break p,
                Ok(p) if Instant::now() > deadline => return Err(format!("{what} ({p}) ended")),
                Err(e) if Instant::now() > deadline => return Err(e),
                _ => thread::sleep(POLL),
            }
        };
        let Some(Guest::Node { qmp, .. }) = self.guests.get_mut(node) else {
            return Err(format!("qmp: no node agent on {node}"));
        };
        if qmp.as_ref().is_none_or(|(p, _)| *p != pid) {
            let q = loop {
                match Qmp::connect(&dir, crate::qmp::SOCKET, &dir.join("qmp.log"), &what) {
                    Ok(q) => break q,
                    Err(e) if Instant::now() > deadline || !alive(pid) => {
                        return Err(format!("{e} (after {SETTLE:?})"));
                    }
                    Err(_) => thread::sleep(POLL),
                }
            };
            *qmp = Some((pid, q));
        }
        qmp.as_mut().expect("connected above").1.execute(cmd)
    }

    /// Run one QMP command on the VM on `node` and return its
    /// `{"return": ...}` line. Connects on first use, waiting up to
    /// [`SETTLE`] for QEMU to create the socket; fails at once if QEMU
    /// exited. The transcript goes to `vm-<node>/qmp.log`.
    pub fn qmp(&mut self, node: &str, cmd: &str) -> Result<String> {
        self.log_command(node, &["qmp", cmd]);
        let dir = self.vm_dir(node);
        if let Some(Guest::Node { .. }) = self.guests.get(node) {
            return self.node_qmp(node, cmd);
        }
        let Some(Guest::Vm { qemu, qmp }) = self.guests.get_mut(node) else {
            return Err(format!("qmp: no VM on {node}"));
        };
        if qmp.is_none() {
            let what = format!("QEMU on {node}");
            let deadline = Instant::now() + SETTLE;
            *qmp = Some(loop {
                match Qmp::connect(&dir, crate::qmp::SOCKET, &dir.join("qmp.log"), &what) {
                    Ok(q) => break q,
                    Err(e) => {
                        if let Some(st) = qemu.try_wait().map_err(|e| e.to_string())? {
                            let err =
                                fs::read_to_string(dir.join("qemu.stderr")).unwrap_or_default();
                            return Err(format!("{what} exited {st}: {err}"));
                        }
                        if Instant::now() > deadline {
                            return Err(format!("{e} (after {SETTLE:?})"));
                        }
                        thread::sleep(POLL);
                    }
                }
            });
        }
        qmp.as_mut().expect("connected above").execute(cmd)
    }

    /// Start `$QEMU_BIN` with the command line from `qemu.rs` on a tap in
    /// `node`'s bridge, without waiting for the guest. QEMU runs in
    /// `vm-<node>/` (its console and QMP socket are relative to it) and
    /// writes qemu.cmdline, console.log, qemu.stderr there; once per run
    /// the `qemu` and `guest` identity files are written too. Returns when
    /// QEMU was started. One VM per node: the vm dir and the tap are per
    /// node.
    ///
    /// With `ram`, guest RAM is a shared `memory-backend-file` on that file
    /// (created here, all zero: a delta standby starts from generation 0; put it on a tmpfs), linked as
    /// `vm-<node>/guest.ram`, so every node keeps the same command line.
    #[allow(clippy::too_many_arguments)]
    fn start_vm(
        &mut self,
        node: &str,
        ip: Ipv4Addr,
        mac: [u8; 6],
        knobs: qemu::Knobs,
        start: Start,
        ram: Option<&Path>,
        again: bool,
    ) -> Result<Instant> {
        if self.guests.contains_key(node) {
            return Err(format!("{node} already runs a guest"));
        }
        let bin = vm::qemu_bin()?;
        let guest = vm::guest()?;
        for (name, text) in [
            ("qemu", vm::qemu_identity(&bin)?),
            ("guest", guest.identity()?),
        ] {
            let p = self.out.join(name);
            if !p.exists() {
                write_new(&p, &text)?;
            }
        }
        let dir = self.vm_dir(node);
        fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let spec = qemu::Vm {
            ip,
            prefix: PREFIX_LEN,
            port: topo::GUEST_PORT_TCP,
            mac,
            forget_seq: knobs.forget_seq,
            writer: knobs.writer,
            kv: knobs.kv,
            marker: knobs.marker,
            udp: knobs.udp,
            bench: knobs.bench,
        };
        // Resolved, so qemu.cmdline replays from its own directory (the
        // working directory QEMU runs in) wherever the run lives.
        let bin = fs::canonicalize(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
        let mut argv = vec![bin.to_string_lossy().into_owned()];
        let backing = match ram {
            Some(file) if again && file.exists() => {
                let len = fs::metadata(file)
                    .map_err(|e| format!("{}: {e}", file.display()))?
                    .len();
                if len != knobs.machine.ram_bytes() {
                    return Err(format!(
                        "{}: {len} bytes, the guest has {}",
                        file.display(),
                        knobs.machine.ram_bytes()
                    ));
                }
                std::os::unix::fs::symlink(file, dir.join(qemu::RAM_FILE))
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                qemu::Ram::SharedFile
            }
            Some(file) => {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(file)
                    .and_then(|f| f.set_len(knobs.machine.ram_bytes()))
                    .map_err(|e| format!("{}: {e}", file.display()))?;
                std::os::unix::fs::symlink(file, dir.join(qemu::RAM_FILE))
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                qemu::Ram::SharedFile
            }
            None => qemu::Ram::Private,
        };
        argv.extend(qemu::guest_args(
            &guest.image(),
            &spec,
            &knobs.machine,
            start,
            backing,
        )?);
        write_new(&dir.join("qemu.cmdline"), &qemu::render(&argv))?;
        if !again {
            // The tap outlives its QEMU: a second one reuses it.
            self.add_tap(node)?;
        }

        let log = dir.join("qemu.stderr");
        let f = File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let f2 = f
            .try_clone()
            .map_err(|e| format!("{}: {e}", log.display()))?;
        let args: Vec<&str> = argv.iter().map(String::as_str).collect();
        let t0 = Instant::now();
        let qemu_child = self
            .command(node, &args)?
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(f)
            .stderr(f2)
            .spawn()
            .map_err(|e| format!("{node}: {}: {e}", argv[0]))?;
        self.guests.insert(
            node.to_string(),
            Guest::Vm {
                qemu: qemu_child,
                qmp: None,
            },
        );
        Ok(t0)
    }

    /// Persistent tap in `node`'s bridge, so it exists (and sits in the
    /// bridge) before QEMU attaches to it; QEMU's death leaves it without
    /// carrier, and it stays.
    fn add_tap(&mut self, node: &str) -> Result<()> {
        self.run(
            node,
            &["ip", "tuntap", "add", "dev", qemu::TAP, "mode", "tap"],
        )?;
        self.run(
            node,
            &["ip", "link", "set", "dev", qemu::TAP, "master", NODE_BRIDGE],
        )?;
        self.run(node, &["ip", "link", "set", "dev", qemu::TAP, "up"])?;
        Ok(())
    }

    /// Wait until the guest on `node` prints that its server listens on
    /// `ip`; fail at once if QEMU exits, or after [`BOOT_TIMEOUT`] from
    /// `t0`. Returns the time since `t0`.
    fn wait_listening(&mut self, node: &str, ip: Ipv4Addr, t0: Instant) -> Result<Duration> {
        let dir = self.vm_dir(node);
        let (console, log) = (dir.join("console.log"), dir.join("qemu.stderr"));
        let ready = format!("{GUEST_READY} {ip}:{}", topo::GUEST_PORT_TCP);
        let deadline = t0 + BOOT_TIMEOUT;
        loop {
            let text = fs::read_to_string(&console).unwrap_or_default();
            if text.lines().any(|l| l.trim_end() == ready) {
                return Ok(t0.elapsed());
            }
            let exited = match self.guests.get_mut(node) {
                Some(Guest::Vm { qemu, .. }) => qemu
                    .try_wait()
                    .map_err(|e| e.to_string())?
                    .map(|st| format!("QEMU exited {st}")),
                Some(Guest::Node { .. }) => match self.node_qemu_pid(node) {
                    Ok(pid) if !alive(pid) => Some(format!("QEMU {pid} ended")),
                    _ => None,
                },
                _ => return Err(format!("wait_listening: no VM on {node}")),
            };
            if exited.is_some() || Instant::now() > deadline {
                let why = exited.unwrap_or_else(|| format!("no '{ready}' within {BOOT_TIMEOUT:?}"));
                let err = fs::read_to_string(&log).unwrap_or_default();
                return Err(format!(
                    "VM on {node}: {why}\nqemu.stderr:\n{err}console.log:\n{text}"
                ));
            }
            thread::sleep(POLL);
        }
    }

    /// "Pull the power": cut every link of `node`, detach a stand-in
    /// guest's NIC (see `detach_guest`; a VM keeps its tap), then SIGKILL
    /// the guest's process (QEMU or the stand-in's server) and wait until
    /// it is reaped. Cuts come first so nothing the guest queued reaches
    /// the switch after the kill. `after_ack` is the client ack that
    /// triggered the kill, if one did. Returns the kill's stamp.
    pub fn kill_node(&mut self, node: &str, after_ack: Option<u64>) -> Result<u64> {
        self.cut_all(&topo::links_of(node))?;
        // A no-op for a VM (see detach_guest).
        self.detach_guest(node)?;
        let kill_t = self.event(|t| RigEvent::Kill {
            t,
            node: node.to_string(),
            after_ack,
        })?;
        self.reap_guest(node)?;
        self.event(|t| RigEvent::Dead {
            t,
            node: node.to_string(),
        })?;
        Ok(kill_t)
    }

    /// Pull the power of `node` in a detection run (FORMATS.md "Rig
    /// log"): freeze its QEMU ([`freeze`]), stamp `kill`, cut its links,
    /// SIGKILL and reap QEMU (`dead`). The node's supervisor, which sends
    /// the heartbeats, runs until the cut, so the kill is stamped before
    /// the heartbeats stop; the frozen QEMU emits nothing after the stamp.
    pub fn kill_node_frozen(&mut self, node: &str, after_ack: Option<u64>) -> Result<u64> {
        freeze(self.qemu_pid(node)?)?;
        let kill_t = self.event(|t| RigEvent::Kill {
            t,
            node: node.to_string(),
            after_ack,
        })?;
        self.cut_all(&topo::links_of(node))?;
        self.reap_guest(node)?;
        self.event(|t| RigEvent::Dead {
            t,
            node: node.to_string(),
        })?;
        Ok(kill_t)
    }

    /// QEMU of `node` dies while the rest of the node lives (its
    /// supervisor, its kernel, its links): frozen first so it emits nothing
    /// after the `kill` stamp, then SIGKILLed and reaped (`dead`). The
    /// links stay up; only a fence cuts them. Returns the kill's stamp.
    pub fn kill_qemu_only(&mut self, node: &str, after_ack: u64) -> Result<u64> {
        freeze(self.qemu_pid(node)?)?;
        let kill_t = self.event(|t| RigEvent::Kill {
            t,
            node: node.to_string(),
            after_ack: Some(after_ack),
        })?;
        if let Some(Guest::Node { .. }) = self.guests.get(node) {
            // QEMU alone: its agent reaps it and ends; its links stay up.
            let pid = self.node_qemu_pid(node)?;
            signal(pid, "KILL")?;
            wait_until(&format!("QEMU {pid} on {node} reaped"), || Ok(!alive(pid)))?;
            self.guests.remove(node);
        } else {
            self.reap_guest(node)?;
        }
        self.event(|t| RigEvent::Dead {
            t,
            node: node.to_string(),
        })?;
        Ok(kill_t)
    }

    /// The fault of a freeze run: SIGSTOP `pid` (`process`, named
    /// `<node>-<name>`, a process this rig started), wait until every
    /// thread of it is stopped, then stamp `freeze` with the client ack
    /// that triggered it. The node's links stay up. Returns the stamp.
    /// Log the plant `what` the caller just armed in `process` as the fault
    /// on `after_ack` (TASK-0169); its stamp.
    pub fn planted_on_ack(&mut self, process: &str, what: &str, after_ack: u64) -> Result<u64> {
        self.event(|t| RigEvent::Plant {
            t,
            process: process.to_string(),
            what: what.to_string(),
            after_ack: Some(after_ack),
        })
    }

    pub fn freeze_on_ack(&mut self, process: &str, pid: u32, after_ack: u64) -> Result<u64> {
        freeze(pid)?;
        self.event(|t| RigEvent::Freeze {
            t,
            process: process.to_string(),
            after_ack: Some(after_ack),
        })
    }

    /// Stop `pid` (`process`, a process this rig started) for `dur`, then
    /// let it go on: a stall, not a fault, so it is logged as a `note`
    /// (a run's one `after-ack` line is its fault). `during` runs every
    /// `every` while it is stopped. Returns the stamps of the stop (every
    /// thread seen stopped) and of the `kill -CONT`.
    pub fn stall(
        &mut self,
        process: &str,
        pid: u32,
        dur: Duration,
        every: Duration,
        during: &mut dyn FnMut(&mut Rig) -> Result<()>,
    ) -> Result<(u64, u64)> {
        freeze(pid)?;
        let stopped = now_ns();
        let end = Instant::now() + dur;
        let mut sampled = Ok(());
        while Instant::now() < end {
            // Resume the process even if a sample failed.
            if sampled.is_ok() {
                sampled = during(self);
            }
            thread::sleep(every.min(end.saturating_duration_since(Instant::now())));
        }
        let st = Command::new("kill")
            .args(["-CONT", &pid.to_string()])
            .status()
            .map_err(|e| format!("kill -CONT {pid}: {e}"))?;
        if !st.success() {
            return Err(format!("kill -CONT {pid}: {st}"));
        }
        let resumed = now_ns();
        sampled?;
        self.event(|t| RigEvent::Note {
            t,
            text: format!(
                "stalled {process} stopped-t {stopped} for {} ms",
                (t - stopped) / 1_000_000
            ),
        })?;
        Ok((stopped, resumed))
    }

    // ---- probes ---------------------------------------------------------

    /// Start one traffic check of `path`; its exit status says if it got
    /// through within `timeout_ms`.
    pub fn start_probe(&mut self, path: &topo::Path, timeout_ms: u64) -> Result<Child> {
        let to = path.to.to_string();
        match path.probe {
            topo::Probe::Ping => {
                let w = format!("{:.3}", timeout_ms as f64 / 1000.0);
                self.spawn(path.from, &["ping", "-n", "-q", "-c", "1", "-W", &w, &to])
            }
            topo::Probe::Guest => {
                let server = format!("{to}:{}", topo::GUEST_PORT_TCP);
                let t = timeout_ms.to_string();
                let exe = self.exe.to_string_lossy().into_owned();
                self.spawn(
                    path.from,
                    &[&exe, "probe", "--server", &server, "--timeout-ms", &t],
                )
            }
        }
    }

    pub fn exe(&self) -> &Path {
        &self.exe
    }

    // ---- node captures --------------------------------------------------

    /// Capture frames entering `ifname` in `node`'s namespace (for a guest
    /// port: what the guest sent, before any gate). Label `<node>-<ifname>`;
    /// the frames are in [`Rig::captured`] after [`Rig::stop_captures`].
    pub fn start_node_capture(&mut self, node: &str, ifname: &str) -> Result<String> {
        let label = format!("{node}-{ifname}");
        if self.captures.iter().any(|c| c.label == label) {
            return Err(format!("capture {label} already running"));
        }
        self.start_capture(node, ifname, &label)?;
        Ok(label)
    }

    /// Frames of a stopped capture: a link name or a node capture's label.
    pub fn captured(&self, label: &str) -> Result<&[pcap::Frame]> {
        self.captured
            .get(label)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("no stopped capture '{label}'"))
    }

    // ---- output gate ----------------------------------------------------

    /// Install the output gate on `node`'s uplink: sch_plug as the root
    /// qdisc of its node-side `up` veth, with a byte limit. It starts
    /// blocked: from now on every frame the node sends to the switch is
    /// held until its epoch is released. Creates `gate.log`. One gate per
    /// rig. Returns the install stamp.
    pub fn gate_install(&mut self, node: &str, limit: u64) -> Result<u64> {
        if self.gate.is_some() {
            return Err("gate: already installed".into());
        }
        let enter = vec![
            "nsenter".to_string(),
            "-t".into(),
            self.pid(node)?.to_string(),
            "-n".into(),
            "--".into(),
        ];
        self.log_command(node, &["gate install", &limit.to_string()]);
        let (g, t) = Gate::install(node, limit, &self.gate_log_path(), enter)?;
        self.gate = Some(g);
        Ok(t)
    }

    /// Gate `node` with QEMU's queue (`filter-bennu`, see
    /// [`Gate::install_queue`]): `sch_plug` on its uplink only observes;
    /// `filter-dump` records every guest frame into [`Rig::emit_dump`]
    /// before the queue holds it, stamped with the host's real time.
    /// The queue is added switched off: it passes frames until the
    /// supervisor switches it on before its first cut ([`Gate::hold`]).
    /// `passthrough` plants a queue that holds nothing. Returns the
    /// install stamp.
    pub fn gate_install_queue(&mut self, node: &str, limit: u64, passthrough: bool) -> Result<u64> {
        if self.gate.is_some() {
            return Err("gate: already installed".into());
        }
        let enter = vec![
            "nsenter".to_string(),
            "-t".into(),
            self.pid(node)?.to_string(),
            "-n".into(),
            "--".into(),
        ];
        self.log_command(node, &["gate install-queue", &limit.to_string()]);
        let log = self.gate_log_path();
        let mut add = |cmd: String| self.qmp(node, &cmd).map(drop);
        let (g, t) = Gate::install_queue(node, limit, &log, enter, || {
            // For a netdev, rx is what it receives from the guest's NIC.
            // Traversed tail to head: the dump (tail) sees each frame
            // before the queue (head) takes it.
            add(format!(
                r#"{{"execute": "object-add", "arguments": {{"qom-type": "filter-dump", "id": "bennu-emit", "netdev": "net0", "queue": "rx", "file": "{EMIT_DUMP}", "maxlen": {CAPTURE_SNAPLEN}, "x-host-clock": true}}}}"#
            ))?;
            add(format!(
                r#"{{"execute": "object-add", "arguments": {{"qom-type": "filter-bennu", "id": "bennu-gate", "netdev": "net0", "queue": "rx", "position": "head", "status": "off", "x-plant-passthrough": {passthrough}}}}}"#
            ))
        })?;
        self.gate = Some(g);
        Ok(t)
    }

    /// The emitter capture of a queue-gated node (`filter-dump`, pcap).
    pub fn emit_dump(&self, node: &str) -> PathBuf {
        self.vm_dir(node).join(EMIT_DUMP)
    }

    /// `gate.log` of this run.
    pub fn gate_log_path(&self) -> PathBuf {
        self.gate_log.clone()
    }

    /// The log of the next gate installed.
    pub fn set_gate_log(&mut self, log: &Path) {
        self.gate_log = log.to_path_buf();
    }

    /// TASK-0134: a new `log` for the queue already installed on `node`
    /// (an earlier supervisor's gate was handed over), for the next
    /// supervisor to attach to; hand it over as after an install.
    pub fn gate_queue_log(&mut self, node: &str, log: &Path) -> Result<u64> {
        if self.gate.is_some() {
            return Err("gate: already installed".into());
        }
        self.gate_log = log.to_path_buf();
        let (g, t) = Gate::queue_log(node, gate::LIMIT_BYTES, log)?;
        self.gate = Some(g);
        Ok(t)
    }

    /// Hand the installed gate to another process (the checkpoint
    /// supervisor, which attaches to `gate.log`): the rig drops its handle
    /// and refuses every later gate call, so there is one writer.
    pub fn gate_hand_over(&mut self) -> Result<()> {
        self.gate
            .take()
            .map(drop)
            .ok_or_else(|| "gate: not installed".to_string())
    }

    fn gate_io(&mut self) -> Result<&mut Gate> {
        self.gate
            .as_mut()
            .ok_or_else(|| "gate: not installed (or handed over)".to_string())
    }

    /// See [`Gate::mark`].
    pub fn gate_mark(&mut self, mark: Mark, epoch: u64) -> Result<u64> {
        self.gate_io()?.mark(mark, epoch)
    }

    /// See [`Gate::filling`].
    pub fn gate_filling(&mut self) -> Result<u64> {
        Ok(self.gate_io()?.filling())
    }

    /// See [`Gate::block`].
    pub fn gate_block(&mut self) -> Result<u64> {
        self.gate_io()?.block()
    }

    /// See [`Gate::release`].
    pub fn gate_release(&mut self, epoch: u64) -> Result<()> {
        self.gate_io()?.release(epoch)
    }

    /// See [`Gate::open`].
    pub fn gate_open(&mut self) -> Result<()> {
        self.gate_io()?.open(false)
    }

    /// See [`Gate::stats`].
    pub fn gate_stats(&mut self) -> Result<gate::Stats> {
        self.gate_io()?.stats()
    }

    // ---- rig log --------------------------------------------------------

    /// Stamp an event with the current time and append it to `rig.log`.
    /// Returns the stamp.
    pub fn event(&mut self, make: impl FnOnce(u64) -> RigEvent) -> Result<u64> {
        self.rig_log.event(make)
    }

    /// From now on, events go to a new rig log at `path` (TASK-0138: one
    /// checker run per failover of a run that fails over several times).
    /// Its kills start empty. Returns the switch's stamp: the new log's
    /// window starts there.
    pub fn switch_log(&mut self, path: &Path) -> Result<u64> {
        self.rig_log.switch(path)
    }

    // ---- fence agent ------------------------------------------------------

    /// Start the fence agent (`witness.rs`) in the switch namespace,
    /// listening on the switch's witness-segment address. A thread of the
    /// rig reads each cut it reports, logs `link-down` per cut link and
    /// `fence <node>`, then lets the agent confirm to the witness, so
    /// `rig.log` keeps one writer and the fence precedes the grant.
    /// `no_cut`: planted, the agent cuts nothing and the rig logs only the
    /// fence (FORMATS.md "Rig log": a planted fence that cuts nothing).
    pub fn start_fence_agent(&mut self, no_cut: bool) -> Result<std::net::SocketAddr> {
        let at = std::net::SocketAddr::from((
            topo::switch_addr(Segment::Wit),
            crate::witness::FENCE_AGENT_PORT,
        ));
        let exe = self.exe.to_string_lossy().into_owned();
        let listen = at.to_string();
        let mut argv = vec![exe.as_str(), "fence-agent", "--listen", &listen];
        if no_cut {
            argv.extend(["--plant", "no-cut"]);
        }
        let log = self.out.join("fence-agent.stderr");
        let mut child = self.spawn_piped(topo::SWITCH, &argv, &log)?;
        let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
        let first = lines
            .next()
            .transpose()
            .map_err(|e| format!("fence agent: {e}"))?
            .unwrap_or_default();
        if !first.starts_with("listening") {
            let _ = child.kill();
            return Err(format!(
                "fence agent did not start: '{first}' {}",
                fs::read_to_string(&log).unwrap_or_default()
            ));
        }
        let rig_log = self.rig_log.clone();
        let mut stdin = child.stdin.take().expect("piped");
        thread::spawn(move || {
            // The child lives as long as the rig (the holder reaps it).
            let _child = child;
            for line in lines.map_while(|l| l.ok()) {
                if let Err(e) = log_fence(&rig_log, &line, &mut stdin) {
                    eprintln!("bennu-rig: fence agent: {e}");
                }
            }
        });
        Ok(at)
    }

    /// The switch-capture evidence the checker needs, from the stopped
    /// captures: `guest-frames`, listing the links of `nodes` (the
    /// manifest's nodes) and every guest frame they carried.
    pub fn write_guest_frames(&self, seen: &[Seen], nodes: &[&str]) -> Result<()> {
        self.write_guest_frames_window(seen, nodes, &self.out, (0, None))
    }

    /// [`Rig::write_guest_frames`] for one window of the run, into `dir`:
    /// the frames from `from` up to `until` (`None`: the captures' stop).
    pub fn write_guest_frames_window(
        &self,
        seen: &[Seen],
        nodes: &[&str],
        dir: &Path,
        (from, until): (u64, Option<u64>),
    ) -> Result<()> {
        let (stop, links) = self
            .capture_stop
            .as_ref()
            .ok_or("write_guest_frames_window before stop_captures")?;
        let until = until.unwrap_or(*stop);
        let window: Vec<Seen> = seen
            .iter()
            .filter(|s| s.t >= from && s.t <= until)
            .cloned()
            .collect();
        let frames = capture::guest_frames(
            &window,
            topo::GUEST_MAC,
            topo::CLIENT_IP,
            until,
            links,
            nodes,
        )?;
        write_new(&dir.join("guest-frames"), &frames.render())
    }
}

/// Log the cut the fence agent reported (`cut <node> <link>...|none`):
/// `link-down` per link, then `fence <node>`; then tell the agent
/// `logged <node>`, which lets it confirm to the witness. A fence of a
/// node the rig already killed changes no authority (the kill did):
/// logged as the note [`FENCE_AFTER_KILL`], so the kill stays the run's
/// one authority change (FORMATS.md `one-authority-change`).
fn log_fence(rig_log: &RigLogFile, line: &str, agent: &mut impl Write) -> Result<()> {
    let (node, links) = crate::witness::parse_cut(line)?;
    for link in links {
        rig_log.event(|t| RigEvent::LinkDown {
            t,
            link,
            after_ack: None,
        })?;
    }
    rig_log.event_knowing_kills(|t, killed| {
        if killed.contains(&node) {
            RigEvent::Note {
                t,
                text: format!("{FENCE_AFTER_KILL} {node}"),
            }
        } else {
            RigEvent::Fence {
                t,
                node: node.clone(),
            }
        }
    })?;
    agent
        .write_all(format!("logged {node}\n").as_bytes())
        .and_then(|()| agent.flush())
        .map_err(|e| format!("stdin: {e}"))
}

/// The note of a fence of a node the rig had killed: `note
/// fence-after-kill <node>`.
pub const FENCE_AFTER_KILL: &str = "fence-after-kill";

/// The stamp of the fence of `node` in a rig log: its `fence` line, or
/// its [`FENCE_AFTER_KILL`] note in a kill run. Pure.
pub fn fence_stamp(rig_log: &str, node: &str) -> Option<u64> {
    rig_log.lines().find_map(|l| {
        let (t, rest) = l.split_once(' ')?;
        let rest = rest.strip_prefix("note ").unwrap_or(rest);
        let (word, n) = rest.split_once(' ')?;
        ((word == "fence" || word == FENCE_AFTER_KILL) && n == node)
            .then(|| t.parse().ok())
            .flatten()
    })
}

/// `rig.log`, the stamp of its last event and the nodes it logged a
/// `kill` of. Shared with the fence agent's thread: every stamp is taken
/// under the lock, so stamps never decrease whichever thread writes (a
/// stepped clock would skew every comparison the checker makes, and is
/// refused).
#[derive(Clone)]
struct RigLogFile(Arc<Mutex<(File, u64, Vec<String>)>>);

impl RigLogFile {
    fn create(path: &Path) -> Result<Self> {
        Ok(RigLogFile(Arc::new(Mutex::new((
            open_rig_log(path)?,
            0,
            Vec::new(),
        )))))
    }

    /// Write on in a new log at `path`, its kills empty; the stamp of the
    /// switch (stamps still never decrease across it).
    fn switch(&self, path: &Path) -> Result<u64> {
        let mut g = self.0.lock().map_err(|e| format!("rig.log lock: {e}"))?;
        let (f, last, killed) = &mut *g;
        *f = open_rig_log(path)?;
        killed.clear();
        let t = now_ns().max(*last);
        *last = t;
        Ok(t)
    }

    fn event(&self, make: impl FnOnce(u64) -> RigEvent) -> Result<u64> {
        self.event_knowing_kills(|t, _| make(t))
    }

    /// As [`RigLogFile::event`]; `make` also gets the nodes killed so far.
    fn event_knowing_kills(&self, make: impl FnOnce(u64, &[String]) -> RigEvent) -> Result<u64> {
        let mut g = self.0.lock().map_err(|e| format!("rig.log lock: {e}"))?;
        let (f, last, killed) = &mut *g;
        let t = now_ns();
        let e = make(t, killed);
        if t < *last {
            return Err(format!(
                "rig.log: event at {t} before the previous one at {last}: {}",
                e.line().trim_end()
            ));
        }
        *last = t;
        f.write_all(e.line().as_bytes())
            .and_then(|()| f.flush())
            .map_err(|e| format!("rig.log: {e}"))?;
        if let RigEvent::Kill { node, .. } = e {
            killed.push(node);
        }
        Ok(t)
    }
}

/// `delay <d>us [rate <r>mbit] limit <n>`: netem's arguments. Pure.
fn netem_args(delay_us: u64, rate_mbit: Option<u32>) -> String {
    let rate = rate_mbit.map_or(String::new(), |r| format!(" rate {r}mbit"));
    format!("delay {delay_us}us{rate} limit {NETEM_LIMIT_PKTS}")
}

/// The `tc -batch` input that shapes `dev` as `n` says, heartbeats
/// apart: a two-band prio root whose band 2 (everything) is netem with
/// the delay and rate, and whose band 1 (UDP to the detector's port, and
/// ICMP) is netem with the delay alone,
/// dequeued first. A real deployment would give heartbeats a priority
/// queue or a path of their own. Pure.
pub(crate) fn shape_batch(dev: &str, n: crate::schedule::Netem) -> String {
    format!(
        "qdisc replace dev {dev} root handle 1: prio bands 2 priomap {}\n\
         qdisc add dev {dev} parent 1:1 handle 10: netem {}\n\
         qdisc add dev {dev} parent 1:2 handle 20: netem {}\n\
         filter add dev {dev} parent 1: protocol ip prio 1 u32 match ip protocol 17 0xff \
         match ip dport {} 0xffff flowid 1:1\n\
         filter add dev {dev} parent 1: protocol ip prio 2 u32 match ip protocol 1 0xff \
         flowid 1:1\n",
        ["1"; 16].join(" "),
        netem_args(n.delay_us, None),
        netem_args(n.delay_us, n.rate_mbit),
        topo::HEARTBEAT_PORT
    )
}

/// The `tc -batch` input for [`Rig::hold_toward_node`]: everything is
/// held except bare TCP acks (flags exactly ACK, no payload: a sender
/// sets PSH on a write's last segment), which pass at once. The hold
/// stands for an ack message in flight, not a slow path: holding the
/// bare acks too stalls the batch itself whenever it exceeds the
/// sender's window, which slow start after idle shrinks to 10 segments
/// after an idle gap longer than the stream's RTO (50 ms floor). A new
/// `sch_plug` holds until released. Assumes no IP options, as
/// [`shape_batch`]'s port match does. Pure.
pub(crate) fn hold_toward_batch(dev: &str) -> String {
    format!(
        "qdisc replace dev {dev} root handle 1: prio bands 2 priomap {}\n\
         qdisc add dev {dev} parent 1:2 handle {HOLD_HANDLE} plug\n\
         filter add dev {dev} parent 1: protocol ip prio 1 u32 match ip protocol 6 0xff \
         match u8 0x10 0x3f at 33 flowid 1:1\n",
        ["1"; 16].join(" "),
    )
}

/// The held band's qdisc in [`hold_toward_batch`].
const HOLD_HANDLE: &str = "20:";

/// The `tc -batch` input that cuts `links`: per link a clsact qdisc and a
/// drop-everything filter in each direction. `replace` keeps the filters
/// of a link already cut, so a second cut of it (a fence after a
/// partition) adds a drop instead of failing. Pure.
pub(crate) fn cut_batch(links: &[String]) -> String {
    let mut s = String::new();
    for l in links {
        s.push_str(&format!("qdisc replace dev {l} clsact\n"));
        for dir in ["ingress", "egress"] {
            s.push_str(&format!("filter add dev {l} {dir} matchall action drop\n"));
        }
    }
    s
}

/// Create `rig.log` with its header.
fn open_rig_log(path: &Path) -> Result<File> {
    let mut f = OpenOptions::new()
        .append(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(rig_log::header().as_bytes())
        .and_then(|()| f.flush())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(f)
}

/// The CPU count the guest init prints at start (`bennu-guest: cpus N`).
/// Pure.
fn guest_cpus(console: &str) -> Option<u32> {
    console.lines().find_map(|l| {
        l.trim_end()
            .strip_prefix("bennu-guest: cpus ")?
            .parse()
            .ok()
    })
}

fn guest_ip(addr_show: &str) -> Result<String> {
    // "2: eth0    inet 10.0.0.100/24 scope global eth0 ..."
    addr_show
        .split_whitespace()
        .skip_while(|w| *w != "inet")
        .nth(1)
        .and_then(|cidr| cidr.split('/').next())
        .map(str::to_string)
        .ok_or_else(|| format!("no IPv4 address in: {addr_show}"))
}

fn check_no_drops(link: &str, tcpdump_stderr: &str) -> Result<()> {
    // "0 packets dropped by kernel"
    let dropped = tcpdump_stderr
        .lines()
        .find_map(|l| l.strip_suffix(" packets dropped by kernel"))
        .and_then(|n| n.trim().parse::<u64>().ok())
        .ok_or_else(|| format!("capture on {link}: no drop counter in: {tcpdump_stderr}"))?;
    if dropped > 0 {
        return Err(format!(
            "capture on {link}: kernel dropped {dropped} frames; the summary would undercount"
        ));
    }
    Ok(())
}

/// SIGKILL a child this rig started, and reap it.
/// Kill `child` and reap it; a node agent (the leader of its own process
/// group) with its whole group. One that already ended is only reaped.
pub(crate) fn stop_tree(child: &mut Child) -> Result<()> {
    if child.try_wait().map_err(|e| e.to_string())?.is_none() {
        let pid = child.id();
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        // Field 5 of stat, the process group, counted after the command name.
        let pgrp = stat
            .rsplit_once(')')
            .and_then(|(_, r)| r.split_whitespace().nth(2)?.parse::<u32>().ok());
        if pgrp == Some(pid) {
            if let Err(e) = signal_group(pid, "KILL") {
                // The group may have died between the check and the signal.
                if child.try_wait().map_err(|e| e.to_string())?.is_none() {
                    return Err(e);
                }
            }
        } else {
            child.kill().map_err(|e| format!("kill {pid}: {e}"))?;
        }
    }
    child.wait().map(drop).map_err(|e| format!("wait: {e}"))
}

/// Whether `pid` runs: it exists and is no zombie.
pub(crate) fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| stat_state(&s))
        .is_some_and(|c| c != 'Z')
}

/// `kill -<sig> <pid>`.
pub(crate) fn signal(pid: u32, sig: &str) -> Result<()> {
    let st = Command::new("kill")
        .args([&format!("-{sig}"), &pid.to_string()])
        .status()
        .map_err(|e| format!("kill -{sig} {pid}: {e}"))?;
    st.success()
        .then_some(())
        .ok_or_else(|| format!("kill -{sig} {pid}: {st}"))
}

/// `kill -<sig> -- -<pgid>`: every process of a node agent's group.
pub(crate) fn signal_group(pgid: u32, sig: &str) -> Result<()> {
    let st = Command::new("kill")
        .args([&format!("-{sig}"), "--", &format!("-{pgid}")])
        .status()
        .map_err(|e| format!("kill -{sig} -{pgid}: {e}"))?;
    st.success()
        .then_some(())
        .ok_or_else(|| format!("kill -{sig} -{pgid}: {st}"))
}

unsafe extern "C" {
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
}
const WNOHANG: i32 = 1;

/// Wait until `pid`, killed with its agent, is gone. Its agent died with
/// it, so it is this process's child now (the rig is PID 1 of the
/// holder's PID namespace) and is reaped here; one the agent reaped first
/// is simply gone.
fn reap_orphan(pid: u32, what: &str) -> Result<()> {
    let p = i32::try_from(pid).map_err(|e| format!("{what}: {e}"))?;
    wait_until(&format!("{what} ({pid}) reaped"), || {
        let mut st = 0;
        // SAFETY: a plain syscall; `st` outlives it.
        unsafe { waitpid(p, &mut st, WNOHANG) };
        Ok(!Path::new(&format!("/proc/{pid}")).exists())
    })
}

fn kill_and_reap(child: &mut Child, what: &str) -> Result<()> {
    child.kill().map_err(|e| format!("kill {what}: {e}"))?;
    child.wait().map_err(|e| format!("wait {what}: {e}"))?;
    Ok(())
}

/// SIGSTOP `pid`, then wait until every thread of it is stopped: a
/// thread in the middle of a syscall (a tap write) finishes it first.
fn freeze(pid: u32) -> Result<()> {
    let st = Command::new("kill")
        .args(["-STOP", &pid.to_string()])
        .status()
        .map_err(|e| format!("kill -STOP {pid}: {e}"))?;
    if !st.success() {
        return Err(format!("kill -STOP {pid}: {st}"));
    }
    wait_until(&format!("every thread of {pid} stopped"), || {
        let dir = format!("/proc/{pid}/task");
        for e in fs::read_dir(&dir).map_err(|e| format!("{dir}: {e}"))? {
            let p = e.map_err(|e| format!("{dir}: {e}"))?.path().join("stat");
            let stat = fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            if !matches!(stat_state(&stat), Some('T' | 't')) {
                return Ok(false);
            }
        }
        Ok(true)
    })
}

/// The state letter of a `/proc/<pid>/stat` line: the first field after
/// the command name, which may itself hold spaces and parentheses. Pure.
fn stat_state(stat: &str) -> Option<char> {
    stat.rsplit_once(')')?.1.trim_start().chars().next()
}

/// CPU list (taskset syntax) that every command in node `ns` runs on:
/// `BENNU_PIN_PRIMARY` for the primary's namespace, `BENNU_PIN_STANDBY`
/// for the standby's, none elsewhere or when unset. The two sides on
/// different sockets keep one side's load off the other's CPUs; memory
/// follows by the kernel's default local allocation. Pure.
fn pin_cpus(ns: &str, var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let key = match ns {
        topo::PRIMARY => "BENNU_PIN_PRIMARY",
        topo::STANDBY => "BENNU_PIN_STANDBY",
        _ => return None,
    };
    var(key).filter(|v| !v.is_empty())
}

/// Poll `cond` until true or [`SETTLE`] passes.
fn wait_until(what: &str, mut cond: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + SETTLE;
    while !cond()? {
        if Instant::now() > deadline {
            return Err(format!("timed out after {SETTLE:?} waiting for {what}"));
        }
        thread::sleep(POLL);
    }
    Ok(())
}

/// Create a run's output directory, which must not exist yet (evidence is
/// never overwritten); missing parents are created.
pub fn create_out_dir(path: &Path) -> Result<()> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(fail)?;
    }
    fs::create_dir(path).map_err(fail)
}

/// Write a file that must not exist yet (evidence is never overwritten).
pub fn write_new(path: &Path, text: &str) -> Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_cpus_reads_the_init_line() {
        assert_eq!(guest_cpus("x\nbennu-guest: cpus 4\ny"), Some(4));
        assert_eq!(guest_cpus("bennu-guest: cpus x"), None);
        assert_eq!(guest_cpus("Run /init as init process"), None);
    }

    #[test]
    fn pin_cpus_per_node_side() {
        let env = |k: &str| match k {
            "BENNU_PIN_PRIMARY" => Some("0-4".to_string()),
            "BENNU_PIN_STANDBY" => Some(String::new()),
            _ => None,
        };
        assert_eq!(pin_cpus(topo::PRIMARY, env), Some("0-4".to_string()));
        assert_eq!(pin_cpus(topo::STANDBY, env), None);
        assert_eq!(pin_cpus(topo::WITNESS, env), None);
    }

    #[test]
    fn stat_state_skips_a_command_name_with_parentheses() {
        assert_eq!(stat_state("42 (qemu) T 1 2"), Some('T'));
        assert_eq!(stat_state("42 (a) b) (c) t 1"), Some('t'));
        assert_eq!(stat_state("42 (CPU 0/KVM) R 1"), Some('R'));
        assert_eq!(stat_state("garbage"), None);
    }

    #[test]
    fn cuts_are_one_batch_in_both_directions() {
        let b = cut_batch(&["primary-up".into(), "primary-wit".into()]);
        assert_eq!(
            b,
            "qdisc replace dev primary-up clsact\n\
             filter add dev primary-up ingress matchall action drop\n\
             filter add dev primary-up egress matchall action drop\n\
             qdisc replace dev primary-wit clsact\n\
             filter add dev primary-wit ingress matchall action drop\n\
             filter add dev primary-wit egress matchall action drop\n"
        );
    }

    #[test]
    fn reads_tcpdump_drop_counter() {
        let ok = "listening on x\n12 packets captured\n26 packets received by filter\n0 packets dropped by kernel\n";
        assert!(check_no_drops("l", ok).is_ok());
        let bad = ok.replace("0 packets dropped", "3 packets dropped");
        assert!(check_no_drops("l", &bad).unwrap_err().contains("dropped 3"));
        assert!(
            check_no_drops("l", "listening on x\n")
                .unwrap_err()
                .contains("no drop counter")
        );
    }

    #[test]
    fn reads_guest_ip() {
        let s = "5: eth0    inet 10.0.0.100/24 scope global eth0\\       valid_lft forever";
        assert_eq!(guest_ip(s).unwrap(), "10.0.0.100");
        assert!(guest_ip("").is_err());
    }
}
