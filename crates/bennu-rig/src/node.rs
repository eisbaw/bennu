//! The node agent (`bennu-rig node --config FILE`, TASK-0137): one process
//! per host that brings up this host's part of the shipping path from one
//! plain-text config and keeps it up.
//!
//! At start, and again whenever its role ends, the node asks the witness
//! for its lease (retrying every [`LEASE_RETRY`] while the witness cannot
//! be reached: a fenced node waits there until the fence is lifted) and
//! picks its role ([`decide`]): primary only if the config says `role
//! primary`, the lease names this node and this node never booted a
//! guest before; otherwise standby.
//!
//! A guest lives only in RAM, so a node that restarts has none: booting a
//! fresh one under a lease that still names it (the standby not yet
//! promoted, or unable to reach the witness) would emit from an empty
//! guest and could re-seed the standby from it (TASK-0176). Every term
//! after the first descends from a running guest (a promotion or a sole
//! grant), so a fresh boot is right only once: the node records it in
//! `<dir>/node-<name>.booted` ([`booted_name`], synced) before QEMU
//! starts, and a node that finds the record comes up a standby. The
//! standby that holds the state then fails over through the witness and
//! re-seeds this node. Starting over with a fresh guest (both nodes lost
//! it) is the operator's step: move the record away.
//!
//! - primary: QEMU starts paused, the node adds the gate (`filter-bennu`,
//!   holding unless the lease names this node) and lets it boot, writes the gate log, and runs
//!   `bennu-rig supervise` under the lease's term. A supervisor that lost
//!   the lease (exit [`supervisor::LOST_LEASE_EXIT`]) makes the node a
//!   standby: its QEMU is stopped and the role chosen again.
//! - standby: a fresh all-zero RAM file, QEMU resident and paused on it
//!   (`-S -incoming defer`, `x-ignore-shared`, `announce-rounds 0`), a
//!   fresh store, and `bennu-rig receive --term lease`. A receiver that
//!   ends resync-needed (exit [`receiver::RESYNC_EXIT`]) is replaced by a
//!   fresh standby. One that promoted (exit 0, the witness granted this
//!   node the next term) makes the node the primary of that term on the
//!   QEMU it promoted (TASK-0138): a supervisor `--start sole`, which
//!   serves unprotected and seeds the first standby that answers the
//!   hello of its term, such as the old primary's node come back.
//!
//! The role's child inherits the node's stdin and stdout (a rig talks to
//! it there); its stderr goes beside its log. Anything else that ends a
//! child (QEMU exits, a role child fails) ends the node with an error,
//! after it stopped what it started. A node killed by a signal stops
//! nothing: its children die with its process group (the rig kills the
//! group; systemd would kill the cgroup). Restarting the node is its
//! supervisor's job (systemd: TASK-0139), not the node's.
//!
//! Files: the node's own log `<dir>/node-<name>.log` (appended across
//! restarts, one line per event, [`render_role`] and friends); each role
//! logs into `<dir>` if its log is not there yet, else into a new
//! `<dir>/<name>-<k>` (k from 2, counting up), so no evidence is
//! overwritten (bounded logs keep the newest [`ROLE_DIRS_KEPT`]); the
//! status file at `status` (`role`, `term`, and for a primary `phase
//! seeding|protected|unprotected`, `protected yes|no` and, after a failed
//! self-check, `degraded <why>` until the next standby's session starts),
//! replaced whole. Each role start reclaims what earlier
//! incarnations left on the RAM tmpfs (`<store>/standby-*`) and keeps one
//! earlier VM directory (`<vm-dir>-old`), TASK-0170.

use std::fs::{self, File};
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::text::now_ns;

use crate::rig::Result;
use crate::{qemu, qmp, receiver, supervisor, witness};

/// The role a node serves in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Primary,
    Standby,
}

impl Role {
    pub fn word(self) -> &'static str {
        match self {
            Role::Primary => "primary",
            Role::Standby => "standby",
        }
    }
}

/// A node's config (see [`parse`] for the file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// This node's name in the witness's lease.
    pub name: String,
    /// The role it starts in if the lease agrees ([`decide`]).
    pub role: Role,
    /// Where the role logs and the node log go.
    pub dir: PathBuf,
    /// QEMU's working directory; the earlier one is moved to `<vm-dir>-old`
    /// (replacing the one before) at each start.
    pub vm_dir: PathBuf,
    /// The QEMU binary and its arguments (one `qemu-arg` per argument),
    /// without the gate, `-pidfile` and `-S -incoming defer`, which the
    /// node adds. Guest RAM is `qemu::RAM_FILE` in the VM directory.
    pub qemu: Vec<String>,
    /// The shared RAM file (on a tmpfs), recreated all zero per QEMU start.
    pub ram_file: PathBuf,
    pub ram_bytes: u64,
    /// The receivers' stores (`standby-<k>`) and the supervisor's cut file.
    pub store: PathBuf,
    pub status: PathBuf,
    /// This node's receiver address, and the peer's.
    pub listen: SocketAddr,
    pub peer: SocketAddr,
    /// Where this node's detector hears heartbeats, and the peer's.
    pub heartbeat: SocketAddr,
    pub peer_heartbeat: SocketAddr,
    /// The peer's kernel, asked once before the witness (TASK-0113).
    pub probe: Option<Ipv4Addr>,
    /// This host's client uplink (TASK-0132): a primary whose carrier is
    /// down steps down, a standby's claim carries it.
    pub uplink: String,
    pub witness: SocketAddr,
    pub heartbeat_ms: u64,
    pub detect_timeout_ms: u64,
    /// `--unprotected-after` and `--reprotect-ms` (`None`: the supervisor's).
    pub unprotected_after: Option<String>,
    pub reprotect_ms: Option<String>,
    /// More `bennu-rig supervise` / `receive` options (the shipping-path
    /// settings, and in a rig the plants), split at spaces.
    pub supervise: Vec<String>,
    pub receive: Vec<String>,
    /// Planted (TASK-0138 AC 2): start in `role` whatever the lease (and
    /// the boot record) says.
    pub plant_ignore_lease: bool,
    /// Planted (TASK-0176): boot a fresh guest whenever the lease names
    /// this node, the boot record not asked.
    pub plant_fresh_boot: bool,
    /// A booting primary protects its guest once QEMU's console (`console.log`
    /// in the VM directory) shows a line starting with this: the seed must
    /// follow the firmware (it rewrites the ROM blocks, which a cut then
    /// ships again: TASK-0056). `None`: at once.
    pub boot_line: Option<String>,
    /// The evidence-log policy of the node and its children (`logs`,
    /// [`crate::evlog`]): `bounded` (the default) or `complete`.
    pub logs: String,
}

/// Retry period of the lease while the witness cannot be reached.
pub const LEASE_RETRY: Duration = Duration::from_secs(1);
/// Child poll period.
const POLL: Duration = Duration::from_millis(20);
/// Bounds QEMU's start up to its monitor answering.
const QEMU_START: Duration = Duration::from_secs(10);

/// Parse a config file: one `<key> <value>` per line, `#` comments and
/// empty lines ignored. Keys: `name`, `role primary|standby`, `dir`,
/// `vm-dir`, `ram-file`, `ram-bytes`, `store`, `status`, `listen`, `peer`,
/// `heartbeat`, `peer-heartbeat`, `witness`, `uplink <interface>`
/// (required); `probe`,
/// `heartbeat-ms`, `detect-timeout-ms`, `unprotected-after`,
/// `reprotect-ms`, `boot-line`, `logs complete|bounded`, `plant
/// ignore-lease|fresh-boot` (at most once); `qemu-arg <arg>`
/// (one argument verbatim, in order; the first is the binary),
/// `supervise <options>` and `receive <options>` (repeatable). Unknown
/// keys and repeats are refused, naming the line. Pure.
pub fn parse(text: &str) -> Result<Config> {
    let mut one: std::collections::BTreeMap<&str, &str> = Default::default();
    let (mut qemu, mut sup, mut recv) = (Vec::new(), Vec::new(), Vec::new());
    for (i, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let bad = |why: &str| format!("config line {}: {why}: '{line}'", i + 1);
        let (k, v) = l
            .split_once(' ')
            .map(|(k, v)| (k, v.trim()))
            .ok_or_else(|| bad("want <key> <value>"))?;
        match k {
            "qemu-arg" => qemu.push(v.to_string()),
            "supervise" => sup.extend(v.split_whitespace().map(String::from)),
            "receive" => recv.extend(v.split_whitespace().map(String::from)),
            "name" | "role" | "dir" | "vm-dir" | "ram-file" | "ram-bytes" | "store" | "status"
            | "listen" | "peer" | "heartbeat" | "peer-heartbeat" | "witness" | "probe"
            | "uplink" | "heartbeat-ms" | "detect-timeout-ms" | "unprotected-after"
            | "reprotect-ms" | "plant" | "boot-line" | "logs" => {
                if one.insert(k, v).is_some() {
                    return Err(bad("given twice"));
                }
            }
            _ => return Err(bad("unknown key")),
        }
    }
    let req = |k: &str| {
        one.get(k)
            .copied()
            .ok_or_else(|| format!("config: '{k}' is required"))
    };
    let sock = |k: &str| -> Result<SocketAddr> {
        let v = req(k)?;
        v.parse().map_err(|e| format!("config: {k} {v}: {e}"))
    };
    let num = |k: &str, default: u64| -> Result<u64> {
        one.get(k).map_or(Ok(default), |v| {
            v.parse().map_err(|e| format!("config: {k} {v}: {e}"))
        })
    };
    if qemu.is_empty() {
        return Err("config: no qemu-arg (the binary first)".into());
    }
    // The plants' names only behind PLANTS: none in a shipping build.
    let (plant_ignore_lease, plant_fresh_boot) = match one.get("plant").copied() {
        None => (false, false),
        Some(_) if !crate::PLANTS => return Err(format!("config: plant: {}", crate::NO_PLANTS)),
        Some("ignore-lease") => (true, false),
        Some("fresh-boot") => (false, true),
        Some(p) => {
            return Err(format!(
                "config: plant {p}: known: ignore-lease, fresh-boot"
            ));
        }
    };
    Ok(Config {
        name: bennu_harness::text::parse_name(req("name")?)?,
        role: match req("role")? {
            "primary" => Role::Primary,
            "standby" => Role::Standby,
            r => return Err(format!("config: role {r}: want primary or standby")),
        },
        dir: PathBuf::from(req("dir")?),
        vm_dir: PathBuf::from(req("vm-dir")?),
        qemu,
        ram_file: PathBuf::from(req("ram-file")?),
        ram_bytes: num("ram-bytes", 0).and_then(|n| match n {
            0 => Err("config: 'ram-bytes' is required (non-zero)".to_string()),
            n => Ok(n),
        })?,
        store: PathBuf::from(req("store")?),
        status: PathBuf::from(req("status")?),
        listen: sock("listen")?,
        peer: sock("peer")?,
        heartbeat: sock("heartbeat")?,
        peer_heartbeat: sock("peer-heartbeat")?,
        probe: one
            .get("probe")
            .map(|v| v.parse().map_err(|e| format!("config: probe {v}: {e}")))
            .transpose()?,
        witness: sock("witness")?,
        uplink: req("uplink")?.to_string(),
        heartbeat_ms: num("heartbeat-ms", crate::poc::HEARTBEAT_MS)?,
        detect_timeout_ms: num("detect-timeout-ms", crate::poc::DETECT_TIMEOUT_MS)?,
        unprotected_after: one.get("unprotected-after").map(|s| s.to_string()),
        reprotect_ms: one.get("reprotect-ms").map(|s| s.to_string()),
        supervise: sup,
        receive: recv,
        plant_ignore_lease,
        plant_fresh_boot,
        boot_line: one.get("boot-line").map(|s| s.to_string()),
        logs: match one.get("logs").copied().unwrap_or("bounded") {
            l @ ("bounded" | "complete") => l.to_string(),
            l => return Err(format!("config: logs {l}: want bounded or complete")),
        },
    })
}

/// The role a node takes under `lease`, `booted` whether it booted a guest
/// before (its record exists): primary only if configured so, the lease
/// names it and it never booted. A node another took over from comes back
/// as a standby; so does one restarted while the lease still names it (its
/// guest died with it); a standby never boots a guest of its own. Planted
/// `ignore_lease`: the node's `first` role is the configured one, whatever
/// the lease and the record say; planted `fresh_boot`: the record is not
/// asked. Pure.
pub fn decide(cfg: &Config, lease: &witness::Lease, first: bool, booted: bool) -> Role {
    let planted_first = first && crate::PLANTS && cfg.plant_ignore_lease;
    let may_boot = !booted || (crate::PLANTS && cfg.plant_fresh_boot);
    match cfg.role {
        Role::Primary if planted_first || (lease.holder == cfg.name && may_boot) => Role::Primary,
        _ => Role::Standby,
    }
}

/// The boot record's name in a node's `dir` ([`decide`]).
pub fn booted_name(name: &str) -> String {
    format!("node-{name}.booted")
}

/// Record durably that this node boots a guest under `term`: the record
/// and its directory synced before QEMU starts, so a crash anywhere in the
/// boot still counts as booted.
fn record_boot(record: &Path, term: u64) -> Result<()> {
    let at = |e: std::io::Error| format!("{}: {e}", record.display());
    let mut f = File::create(record).map_err(at)?;
    writeln!(f, "booted term {term} at {}", now_ns())
        .and_then(|()| f.sync_all())
        .map_err(at)?;
    let dir = record
        .parent()
        .ok_or_else(|| format!("{}: no directory", record.display()))?;
    File::open(dir).and_then(|d| d.sync_all()).map_err(at)
}

/// The supervisor's arguments (after the subcommand) for a primary
/// under `term`, logging into `logs`. Pure.
pub fn supervise_args(cfg: &Config, term: u64, logs: &Path) -> Vec<String> {
    let p = |p: &Path| p.to_string_lossy().into_owned();
    let mut a: Vec<String> = [
        "--vm-dir",
        &p(&cfg.vm_dir),
        "--gate-log",
        &p(&logs.join("gate.log")),
        "--standby",
        &cfg.peer.to_string(),
        "--file",
        &p(&cfg.store.join("cut")),
        "--log",
        &p(&logs.join("supervisor.log")),
        "--ram",
        &p(&cfg.ram_file),
        "--capture",
        "cut",
        "--gate",
        "queue",
        "--heartbeat",
        &cfg.peer_heartbeat.to_string(),
        "--heartbeat-ms",
        &cfg.heartbeat_ms.to_string(),
        "--witness-heartbeat",
        &cfg.witness.to_string(),
        "--term",
        &term.to_string(),
        "--node",
        &cfg.name,
        "--uplink",
        &cfg.uplink,
        "--status",
        &p(&cfg.status),
        "--logs",
        &cfg.logs,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(u) = &cfg.unprotected_after {
        a.extend(["--unprotected-after".into(), u.clone()]);
    }
    if let Some(r) = &cfg.reprotect_ms {
        a.extend(["--reprotect-ms".into(), r.clone()]);
    }
    a.extend(cfg.supervise.iter().cloned());
    a
}

/// The receiver's arguments for a standby storing into `store`, logging
/// into `logs`; it takes its term from the witness's lease. Pure.
pub fn receive_args(cfg: &Config, store: &Path, logs: &Path) -> Vec<String> {
    let p = |p: &Path| p.to_string_lossy().into_owned();
    let mut a: Vec<String> = [
        "--listen",
        &cfg.listen.to_string(),
        "--dir",
        &p(store),
        "--log",
        &p(&logs.join("receiver.log")),
        "--ram",
        &p(&cfg.ram_file),
        "--heartbeat",
        &cfg.heartbeat.to_string(),
        "--heartbeat-timeout-ms",
        &cfg.detect_timeout_ms.to_string(),
        "--vm-dir",
        &p(&cfg.vm_dir),
        "--witness",
        &cfg.witness.to_string(),
        "--term",
        "lease",
        "--node",
        &cfg.name,
        "--uplink",
        &cfg.uplink,
        "--logs",
        &cfg.logs,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(ip) = cfg.probe {
        a.extend(["--probe".into(), ip.to_string()]);
    }
    a.extend(cfg.receive.iter().cloned());
    a
}

/// QEMU's command line for `role`: the configured one plus the pid file
/// and `-S` (the node adds the gate before the guest runs) and, for a
/// standby, `-incoming defer`. Pure.
pub fn qemu_argv(cfg: &Config, role: Role) -> Vec<String> {
    let mut a = cfg.qemu.clone();
    a.extend(["-pidfile", PIDFILE, "-S"].map(String::from));
    if role == Role::Standby {
        a.extend(["-incoming", "defer"].map(String::from));
    }
    a
}

/// The output gate, added at QEMU's start (`-object` creates only QEMU's
/// own filter types after the netdevs): `filter-bennu` at the head of the
/// guest's netdev. Switched off (`holding` false) it passes output until
/// the supervisor holds before its first cut; on, it holds everything.
/// The supervisor's gate driver names it [`GATE_ID`]. Pure.
pub fn gate_add(holding: bool) -> String {
    let status = if holding { "on" } else { "off" };
    format!(
        r#"{{"execute": "object-add", "arguments": {{"qom-type": "filter-bennu", "id": "{GATE_ID}", "netdev": "net0", "queue": "rx", "position": "head", "status": "{status}"}}}}"#
    )
}

/// `filter-bennu`'s object id (the supervisor's gate driver names it).
pub const GATE_ID: &str = "bennu-gate";
/// QEMU's pid file, in its VM directory.
pub const PIDFILE: &str = "qemu.pid";

/// The node log's name in `dir`.
pub fn log_name(name: &str) -> String {
    format!("node-{name}.log")
}

/// The node-log line of a role start. Pure.
pub fn render_role(role: Role, term: u64, logs: &Path) -> String {
    format!("role {} term {term} logs {}", role.word(), logs.display())
}

/// The role starts in a node log, in order: (stamp, role, term, logs). Pure.
pub fn roles(log: &str) -> Vec<(u64, String, u64, PathBuf)> {
    log.lines()
        .filter_map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
            [t, "role", r, "term", term, "logs", ref rest @ ..] => Some((
                t.parse().ok()?,
                r.to_string(),
                term.parse().ok()?,
                PathBuf::from(rest.join(" ")),
            )),
            _ => None,
        })
        .collect()
}

/// The pid of the newest `<what> pid <n>` line of a node log. Pure.
pub fn last_pid(log: &str, what: &str) -> Option<u32> {
    log.lines()
        .rev()
        .find_map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
            [_, w, "pid", n] if w == what => n.parse().ok(),
            _ => None,
        })
}

/// Run the node until something it does not handle ends it (see the
/// module doc). Never returns `Ok` while it serves.
pub fn run(cfg: &Config, config_path: &Path) -> Result<()> {
    crate::evlog::set_policy(&cfg.logs)?;
    fs::create_dir_all(&cfg.dir).map_err(|e| format!("{}: {e}", cfg.dir.display()))?;
    let mut log = NodeLog::open(&cfg.dir.join(log_name(&cfg.name)))?;
    log.line(&format!("start config {}", config_path.display()))?;
    check_supervise(cfg)?;
    let mut first = true;
    loop {
        let lease = wait_lease(cfg, &mut log)?;
        let record = cfg.dir.join(booted_name(&cfg.name));
        let booted = record.exists();
        let role = decide(cfg, &lease, first, booted);
        first = false;
        if crate::PLANTS
            && cfg.plant_ignore_lease
            && role == Role::Primary
            && lease.holder != cfg.name
        {
            log.line(&format!("planted-ignore-lease holder {}", lease.holder))?;
        }
        if booted && cfg.role == Role::Primary && lease.holder == cfg.name {
            // The lease still names this node, whose guest died with it.
            let what = if crate::PLANTS && cfg.plant_fresh_boot {
                "planted-fresh-boot"
            } else {
                "booted-before"
            };
            log.line(&format!(
                "{what} term {} record {}",
                lease.term,
                record.display()
            ))?;
        }
        if role == Role::Primary {
            record_boot(&record, lease.term)?;
        }
        let next = match role {
            Role::Primary => serve_primary(cfg, &lease, &mut log)?,
            Role::Standby => serve_standby(cfg, lease.term, &mut log)?,
        };
        log.line(&format!("again {next}"))?;
    }
}

/// Refuse a supervisor setting the shipping path refuses before anything
/// starts (`supervise --check yes`), naming it.
fn check_supervise(cfg: &Config) -> Result<()> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    // Both ways this node runs a supervisor: booting, and promoted (sole).
    for sole in [false, true] {
        let mut args = supervise_args(cfg, 1, &cfg.dir);
        if sole {
            args.extend(["--start".into(), "sole".into()]);
        }
        args.extend(["--check".into(), "yes".into()]);
        let out = Command::new(&exe)
            .arg("supervise")
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "the supervisor refuses this config: {}",
                err.trim()
                    .trim_start_matches("bennu-rig supervise: error: ")
                    .trim_start_matches("bennu supervise: error: ")
            ));
        }
    }
    Ok(())
}

/// The witness's lease; while it cannot be reached, retried every
/// [`LEASE_RETRY`] (logged once per stretch).
fn wait_lease(cfg: &Config, log: &mut NodeLog) -> Result<witness::Lease> {
    let mut said = false;
    loop {
        match witness::lease(cfg.witness, Duration::from_millis(500)) {
            Ok(l) => {
                log.line(&format!("lease {} {}", l.term, l.holder))?;
                return Ok(l);
            }
            Err(e) if !said => {
                log.line(&format!("lease-unreachable {e}"))?;
                said = true;
            }
            Err(_) => {}
        }
        thread::sleep(LEASE_RETRY);
    }
}

/// Boot the guest and protect it under the lease's term until the
/// supervisor lost the lease (returns why, for the next role); anything
/// else is an error. The gate holds from the start unless the lease names
/// this node (only the planted ignore-lease start gets here otherwise,
/// and its supervisor then refuses to serve).
fn serve_primary(cfg: &Config, lease: &witness::Lease, log: &mut NodeLog) -> Result<String> {
    let term = lease.term;
    let mut kids = Kids::default();
    kids.qemu = Some(start_qemu(cfg, Role::Primary, log)?);
    prepare(cfg, Role::Primary, lease.holder != cfg.name)?;
    if let Some(line) = &cfg.boot_line {
        wait_booted(cfg, line, kids.qemu.as_mut().expect("started above"))?;
        log.line("booted")?;
    }
    protect(cfg, term, false, kids, log)
}

/// Run the supervisor on this node's QEMU under `term` (`sole`: no standby
/// yet, a promoted node's) until it lost the lease (returns why, for the
/// next role); anything else is an error.
fn protect(
    cfg: &Config,
    term: u64,
    sole: bool,
    mut kids: Kids,
    log: &mut NodeLog,
) -> Result<String> {
    let logs = role_dir(cfg, &PRIMARY_FILES, log)?;
    log.line(&render_role(Role::Primary, term, &logs))?;
    // gate.log: the supervisor creates it (TASK-0164).
    let mut args = supervise_args(cfg, term, &logs);
    if sole {
        args.extend(["--start".into(), "sole".into()]);
    }
    let sup = spawn_role(&mut kids, "supervise", &args, &logs, log)?;
    match kids.wait()? {
        Ended::Role(st) if st.code() == Some(supervisor::LOST_LEASE_EXIT.into()) => {
            log.line(&format!("supervisor exited {st}: lost the lease"))?;
            kids.stop()?;
            Ok("lost-lease".into())
        }
        e => Err(kids.fail(e, sup, log)),
    }
}

/// A resident standby until its receiver asks for a resync (returns why);
/// once it promoted, the primary of the granted term ([`protect`]).
fn serve_standby(cfg: &Config, term: u64, log: &mut NodeLog) -> Result<String> {
    let logs = role_dir(cfg, &STANDBY_FILES, log)?;
    log.line(&render_role(Role::Standby, term, &logs))?;
    write_status(&cfg.status, &format!("role standby\nterm {term}\n"))?;
    let store = fresh_store(cfg, log)?;
    let mut kids = Kids::default();
    kids.qemu = Some(start_qemu(cfg, Role::Standby, log)?);
    // Paused until promoted, and promoted only on the witness's grant to
    // this node: its output may pass from then on.
    prepare(cfg, Role::Standby, false)?;
    let recv = spawn_role(
        &mut kids,
        "receive",
        &receive_args(cfg, &store, &logs),
        &logs,
        log,
    )?;
    match kids.wait()? {
        Ended::Role(st) if st.code() == Some(receiver::RESYNC_EXIT.into()) => {
            log.line(&format!("receiver exited {st}: resync-needed"))?;
            kids.stop()?;
            Ok("resync-needed".into())
        }
        Ended::Role(st) if st.success() => {
            // The receiver promotes only on the witness's grant to this
            // node: the lease names it, under the granted term.
            let lease = witness::lease_within(cfg.witness, PROMOTED_LEASE)?;
            if lease.holder != cfg.name {
                let e = format!(
                    "the receiver ended {st}, but the lease is {} held by {}",
                    lease.term, lease.holder
                );
                let _ = log.line(&format!("end {e}"));
                return Err(e);
            }
            let term = lease.term;
            log.line(&format!("promoted term {term}"))?;
            protect(cfg, term, true, kids, log)
        }
        e => Err(kids.fail(e, recv, log)),
    }
}

/// Bounds the lease read after a promotion (the witness just granted it).
const PROMOTED_LEASE: Duration = Duration::from_secs(5);

/// Role log directories (`<dir>/<name>-<k>`) a node keeps: older ones are
/// removed as a new one is made (TASK-0170).
pub const ROLE_DIRS_KEPT: usize = 8;

/// The files a role writes into its directory.
const PRIMARY_FILES: [&str; 3] = ["supervisor.log", "supervisor.stderr", "gate.log"];
const STANDBY_FILES: [&str; 2] = ["receiver.log", "receiver.stderr"];

/// `<dir>` if it holds none of a role's `files`, else `<dir>/<name>-<k>`
/// for the next k after the highest there (created): a role that ended
/// early (a supervisor refused before it opened its log) leaves its gate
/// log and stderr behind. With bounded logs only the newest
/// [`ROLE_DIRS_KEPT`] `<name>-<k>` stay; k keeps counting up, so the
/// directories stay in the order their roles ran.
fn role_dir(cfg: &Config, files: &[&str], log: &mut NodeLog) -> Result<PathBuf> {
    let dir_k = |k: usize| match k {
        1 => cfg.dir.clone(),
        k => cfg.dir.join(format!("{}-{k}", cfg.name)),
    };
    let k = if files.iter().all(|f| !cfg.dir.join(f).exists()) {
        1
    } else {
        let prefix = format!("{}-", cfg.name);
        let highest = fs::read_dir(&cfg.dir)
            .map_err(|e| format!("{}: {e}", cfg.dir.display()))?
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                e.file_name()
                    .to_string_lossy()
                    .strip_prefix(&prefix)?
                    .parse::<usize>()
                    .ok()
            })
            .max()
            .unwrap_or(1);
        highest + 1
    };
    let d = dir_k(k);
    fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    if crate::evlog::bounded() {
        for j in 2..=k.saturating_sub(ROLE_DIRS_KEPT) {
            reclaim(&dir_k(j), log)?;
        }
    }
    Ok(d)
}

/// An empty `<store>/standby-<k>` (created), the earlier incarnations'
/// `standby-*` removed first: their redo records sit on the RAM tmpfs,
/// and nothing reads them once their receiver ended.
fn fresh_store(cfg: &Config, log: &mut NodeLog) -> Result<PathBuf> {
    // On a tmpfs it is gone after a reboot: made, not required.
    fs::create_dir_all(&cfg.store).map_err(|e| format!("{}: {e}", cfg.store.display()))?;
    let entries = fs::read_dir(&cfg.store).map_err(|e| format!("{}: {e}", cfg.store.display()))?;
    for e in entries {
        let p = e
            .map_err(|e| format!("{}: {e}", cfg.store.display()))?
            .path();
        if p.is_dir()
            && p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("standby-"))
        {
            reclaim(&p, log)?;
        }
    }
    let d = (1..)
        .map(|k| cfg.store.join(format!("standby-{k}")))
        .find(|d| !d.exists())
        .expect("an unused directory");
    fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    Ok(d)
}

/// Remove an earlier incarnation's directory `d` (gone already is fine),
/// logged. A failure is logged and the node goes on: it costs space.
fn reclaim(d: &Path, log: &mut NodeLog) -> Result<()> {
    match fs::remove_dir_all(d) {
        Ok(()) => log.line(&format!("reclaimed {}", d.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => log.line(&format!("reclaim-failed {}: {e}", d.display())),
    }
}

/// Start QEMU for `role` in a fresh VM directory on a fresh all-zero RAM
/// file; returns once its pid file names it.
fn start_qemu(cfg: &Config, role: Role, log: &mut NodeLog) -> Result<Child> {
    let dir = &cfg.vm_dir;
    if dir.exists() {
        // One earlier QEMU's directory is kept, as `<vm-dir>-old`.
        let old = PathBuf::from(format!("{}-old", dir.display()));
        reclaim(&old, log)?;
        fs::rename(dir, &old)
            .map_err(|e| format!("{} -> {}: {e}", dir.display(), old.display()))?;
    }
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Some(parent) = cfg.ram_file.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    // Truncated first: a standby's RAM starts as generation 0, all zero.
    File::create(&cfg.ram_file)
        .and_then(|f| f.set_len(cfg.ram_bytes))
        .map_err(|e| format!("{}: {e}", cfg.ram_file.display()))?;
    std::os::unix::fs::symlink(&cfg.ram_file, dir.join(qemu::RAM_FILE))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let argv = qemu_argv(cfg, role);
    fs::write(dir.join("qemu.cmdline"), qemu::render(&argv))
        .map_err(|e| format!("{}/qemu.cmdline: {e}", dir.display()))?;
    let err = dir.join("qemu.stderr");
    let f = File::create(&err).map_err(|e| format!("{}: {e}", err.display()))?;
    let f2 = f
        .try_clone()
        .map_err(|e| format!("{}: {e}", err.display()))?;
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(f)
        .stderr(f2)
        .spawn()
        .map_err(|e| format!("{}: {e}", argv[0]))?;
    let deadline = Instant::now() + QEMU_START;
    let pid = loop {
        if let Ok(t) = fs::read_to_string(dir.join(PIDFILE))
            && let Ok(p) = t.trim().parse::<u32>()
        {
            break p;
        }
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!(
                "QEMU exited {st}: {}",
                fs::read_to_string(&err).unwrap_or_default()
            ));
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("QEMU wrote no {PIDFILE} within {QEMU_START:?}"));
        }
        thread::sleep(POLL);
    };
    if pid != child.id() {
        return Err(format!("{PIDFILE} says {pid}, QEMU is {}", child.id()));
    }
    log.line(&format!("qemu pid {pid}"))?;
    Ok(child)
}

/// Bounds a guest's boot up to its [`Config::boot_line`].
const BOOT: Duration = Duration::from_secs(60);

/// Wait until the console shows a line starting with `line`; fails if
/// QEMU ends first or after [`BOOT`].
fn wait_booted(cfg: &Config, line: &str, qemu: &mut Child) -> Result<()> {
    let console = cfg.vm_dir.join(qemu::CONSOLE);
    let deadline = Instant::now() + BOOT;
    loop {
        let text = fs::read_to_string(&console).unwrap_or_default();
        if text.lines().any(|l| l.starts_with(line)) {
            return Ok(());
        }
        if let Some(st) = qemu.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("QEMU exited {st} before the guest booted"));
        }
        if Instant::now() > deadline {
            return Err(format!(
                "no console line '{line}' within {BOOT:?} ({})",
                console.display()
            ));
        }
        thread::sleep(POLL);
    }
}

/// QEMU just started, paused, for `role`: the output gate ([`gate_add`]),
/// then a primary runs; a resident standby gets RAM out of the stream it
/// will load and no announce at its end (QEMU announces even while
/// paused). Done on the supervisor's monitor, which the role's process
/// takes over after.
fn prepare(cfg: &Config, role: Role, holding: bool) -> Result<()> {
    let deadline = Instant::now() + QEMU_START;
    let transcript = cfg.vm_dir.join("qmp-node.log");
    let mut q = loop {
        match qmp::Qmp::connect(
            &cfg.vm_dir,
            qmp::SUPERVISOR_SOCKET,
            &transcript,
            "QEMU (node)",
        ) {
            Ok(q) => break q,
            Err(e) if Instant::now() > deadline => return Err(e),
            Err(_) => thread::sleep(POLL),
        }
    };
    q.execute(&gate_add(holding))?;
    match role {
        Role::Standby => {
            q.execute(supervisor::X_IGNORE_SHARED)?;
            q.execute(crate::poc::ANNOUNCE_OFF)?;
        }
        // Gated before its first instruction.
        Role::Primary => drop(q.execute(r#"{"execute": "cont"}"#)?),
    }
    Ok(())
}

/// Start `bennu-rig <sub> <args>` with this node's stdin and stdout; its
/// stderr is copied line by line to `<logs>/<role>.stderr` (an evidence
/// log under the node's policy) and to the node's own stderr. Through a
/// pipe the node reads, never a file of the role's: `eprintln!` panics
/// when its write fails (a full file system). Returns the role's name.
fn spawn_role(
    kids: &mut Kids,
    sub: &str,
    args: &[String],
    logs: &Path,
    log: &mut NodeLog,
) -> Result<&'static str> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let name = if sub == "supervise" {
        "supervisor"
    } else {
        "receiver"
    };
    let err = logs.join(format!("{name}.stderr"));
    let mut sink = crate::evlog::Sink::create_new(&err)?;
    let mut child = Command::new(&exe)
        .arg(sub)
        .args(args)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} {sub}: {e}", exe.display()))?;
    let pipe = child.stderr.take().expect("piped");
    thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(pipe).lines().map_while(|l| l.ok()) {
            let _ = writeln!(sink, "{line}");
            let _ = writeln!(std::io::stderr(), "node: {name}: {line}");
        }
    });
    log.line(&format!("{name} pid {}", child.id()))?;
    kids.role = Some((child, err));
    Ok(name)
}

/// What ended first.
#[derive(Debug)]
enum Ended {
    Role(ExitStatus),
    Qemu(ExitStatus),
}

/// The node's children: QEMU and the role's process (with its stderr
/// file). Dropped, whatever still runs is killed.
#[derive(Default)]
struct Kids {
    qemu: Option<Child>,
    role: Option<(Child, PathBuf)>,
}

impl Kids {
    /// Wait until QEMU or the role's process ends.
    fn wait(&mut self) -> Result<Ended> {
        loop {
            if let Some((c, _)) = self.role.as_mut()
                && let Some(st) = c.try_wait().map_err(|e| e.to_string())?
            {
                self.role.take();
                return Ok(Ended::Role(st));
            }
            if let Some(c) = self.qemu.as_mut()
                && let Some(st) = c.try_wait().map_err(|e| e.to_string())?
            {
                self.qemu.take();
                return Ok(Ended::Qemu(st));
            }
            thread::sleep(POLL);
        }
    }

    /// Kill and reap whatever still runs.
    fn stop(&mut self) -> Result<()> {
        let role = self.role.take().map(|(c, _)| c);
        for mut c in [role, self.qemu.take()].into_iter().flatten() {
            c.kill()
                .and_then(|()| c.wait().map(drop))
                .map_err(|e| format!("stop child: {e}"))?;
        }
        Ok(())
    }

    /// The node's end on `e`: logged, children stopped, the error.
    fn fail(&mut self, e: Ended, role: &str, log: &mut NodeLog) -> String {
        let what = match e {
            Ended::Role(st) => format!("{role} exited {st}"),
            Ended::Qemu(st) => format!("QEMU exited {st}"),
        };
        let _ = log.line(&format!("end {what}"));
        let _ = self.stop();
        what
    }
}

impl Drop for Kids {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Replace the status file whole (staged, renamed).
fn write_status(path: &Path, text: &str) -> Result<()> {
    crate::evlog::write_status(path, text)
}

/// The node log: appended one whole line at a time, stamped, also on stderr.
struct NodeLog(crate::evlog::Sink);

impl NodeLog {
    fn open(path: &Path) -> Result<NodeLog> {
        crate::evlog::Sink::append_or_create(path).map(NodeLog)
    }

    fn line(&mut self, text: &str) -> Result<()> {
        let line = format!("{} {text}\n", now_ns());
        let _ = write!(std::io::stderr(), "node: {line}");
        self.0
            .write_all(line.as_bytes())
            .map_err(|e| format!("node log: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "\
# a node
name primary
role primary
dir /run/out
vm-dir /run/out/vm-primary
ram-file /run/ram/guest.ram
ram-bytes 134217728
store /run/ram
status /run/out/status-primary
listen 10.0.1.1:4445
peer 10.0.1.2:4445
heartbeat 10.0.1.1:4446
peer-heartbeat 10.0.1.2:4446
witness 10.0.3.3:4450
uplink up
qemu-arg /bin/qemu
qemu-arg -append
qemu-arg console=ttyS0 quiet
supervise --pages xlz4
supervise --live-seed 2
";

    fn lease(term: u64, holder: &str) -> witness::Lease {
        witness::Lease {
            term,
            holder: holder.into(),
        }
    }

    #[test]
    fn parses_a_config_keeping_qemu_arguments_whole() {
        let c = parse(CONFIG).unwrap();
        assert_eq!(c.qemu, ["/bin/qemu", "-append", "console=ttyS0 quiet"]);
        assert_eq!(c.supervise, ["--pages", "xlz4", "--live-seed", "2"]);
        assert_eq!(c.heartbeat_ms, crate::poc::HEARTBEAT_MS);
        assert_eq!(c.probe, None);
    }

    #[test]
    fn refuses_unknown_repeated_and_missing_keys_naming_them() {
        let e = parse(&format!("{CONFIG}inflight 2\n")).unwrap_err();
        assert!(e.contains("unknown key") && e.contains("inflight 2"), "{e}");
        let e = parse(&format!("{CONFIG}name standby\n")).unwrap_err();
        assert!(e.contains("given twice"), "{e}");
        let e = parse(&CONFIG.replace("witness 10.0.3.3:4450\n", "")).unwrap_err();
        assert!(e.contains("'witness' is required"), "{e}");
    }

    #[test]
    fn primary_only_with_the_lease() {
        let c = parse(CONFIG).unwrap();
        assert_eq!(decide(&c, &lease(1, "primary"), true, false), Role::Primary);
        assert_eq!(decide(&c, &lease(2, "standby"), true, false), Role::Standby);
        let s = Config {
            role: Role::Standby,
            ..c.clone()
        };
        assert_eq!(decide(&s, &lease(3, "primary"), true, false), Role::Standby);
        let planted = Config {
            plant_ignore_lease: true,
            ..c
        };
        assert_eq!(
            decide(&planted, &lease(2, "standby"), true, true),
            Role::Primary
        );
        assert_eq!(
            decide(&planted, &lease(2, "standby"), false, false),
            Role::Standby
        );
    }

    #[test]
    fn a_node_that_booted_never_boots_again_whatever_the_term() {
        let c = parse(CONFIG).unwrap();
        // Restarted before the standby took over, after a promotion of its
        // own, or after going sole: the lease names it, no fresh guest.
        for t in [1, 3, 4] {
            assert_eq!(
                decide(&c, &lease(t, "primary"), true, true),
                Role::Standby,
                "term {t}"
            );
            assert_eq!(
                decide(&c, &lease(t, "primary"), false, true),
                Role::Standby,
                "term {t}"
            );
        }
        let planted = Config {
            plant_fresh_boot: true,
            ..c
        };
        assert_eq!(
            decide(&planted, &lease(1, "primary"), false, true),
            Role::Primary
        );
        assert_eq!(
            decide(&planted, &lease(2, "standby"), true, true),
            Role::Standby
        );
    }

    #[test]
    fn plants_are_named_one_at_a_time() {
        let c = parse(&format!("{CONFIG}plant fresh-boot\n")).unwrap();
        assert!(c.plant_fresh_boot && !c.plant_ignore_lease);
        let e = parse(&format!("{CONFIG}plant nope\n")).unwrap_err();
        assert!(e.contains("known: ignore-lease, fresh-boot"), "{e}");
        let e = parse(&format!("{CONFIG}plant fresh-boot\nplant ignore-lease\n")).unwrap_err();
        assert!(e.contains("given twice"), "{e}");
    }

    #[test]
    fn the_boot_record_is_written_whole() {
        let d = std::env::temp_dir().join(format!("bennu-node-record-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let r = d.join(booted_name("primary"));
        record_boot(&r, 7).unwrap();
        assert!(
            fs::read_to_string(&r)
                .unwrap()
                .starts_with("booted term 7 at ")
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn standby_qemu_is_the_primary_s_plus_incoming() {
        let c = parse(CONFIG).unwrap();
        let (p, s) = (qemu_argv(&c, Role::Primary), qemu_argv(&c, Role::Standby));
        assert_eq!(s[..p.len()], p[..]);
        assert_eq!(s[p.len()..], ["-incoming", "defer"]);
        assert!(p.ends_with(&[
            "-pidfile".to_string(),
            PIDFILE.to_string(),
            "-S".to_string()
        ]));
    }

    #[test]
    fn arguments_carry_the_term_and_the_extras_last() {
        let c = parse(CONFIG).unwrap();
        let a = supervise_args(&c, 3, Path::new("/run/out/primary-2"));
        let at = a.iter().position(|x| x == "--term").unwrap();
        assert_eq!(a[at + 1], "3");
        assert_eq!(a[a.len() - 4..], ["--pages", "xlz4", "--live-seed", "2"]);
        assert!(a.contains(&"/run/out/primary-2/gate.log".to_string()));
        let r = receive_args(&c, Path::new("/run/ram/standby-1"), Path::new("/run/out"));
        let at = r.iter().position(|x| x == "--term").unwrap();
        assert_eq!(r[at + 1], "lease");
    }

    #[test]
    fn the_gate_holds_unless_the_lease_names_the_node() {
        assert!(gate_add(true).contains(r#""status": "on""#));
        assert!(gate_add(false).contains(r#""status": "off""#));
        assert!(gate_add(true).contains(GATE_ID));
    }

    #[test]
    fn reads_roles_and_pids_from_the_node_log() {
        let log = "1 start config /c\n2 lease 1 primary\n3 role standby term 1 logs /out\n\
                   4 qemu pid 10\n5 receiver pid 11\n6 again resync-needed\n\
                   7 role standby term 2 logs /out/standby-2\n8 qemu pid 12\n";
        let r = roles(log);
        assert_eq!(r.len(), 2);
        assert_eq!(
            r[1],
            (7, "standby".into(), 2, PathBuf::from("/out/standby-2"))
        );
        assert_eq!(last_pid(log, "qemu"), Some(12));
        assert_eq!(last_pid(log, "receiver"), Some(11));
        assert_eq!(last_pid(log, "supervisor"), None);
    }
}
