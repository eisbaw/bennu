//! PoC-A primary side (`remus-rig supervise`, PRD stage 1): a process of
//! its own in the primary's network namespace, with its own QMP monitor
//! (`supervisor.sock`) and the output gate handed over by the rig. Per
//! epoch, strictly in this order:
//!
//! 1. QMP `stop`; gate `block` (the guest is stopped, so no frame produced
//!    after the cut joins the closing epoch);
//! 2. migrate the whole machine to the checkpoint file (stock QEMU,
//!    `file:` URI on a tmpfs) and wait for `completed` and `postmigrate`;
//! 3. `cont` (a completed migration leaves the VM in postmigrate, and a
//!    second migrate is refused until `cont`, so this order is fixed);
//! 4. ship the file over the replication link and wait for `stored E`;
//! 5. gate `release` of E.
//!
//! One epoch in flight: the next cut waits for the release, and periodic
//! ticks that pass meanwhile are skipped (`checkpoint::next_tick`). The
//! guest runs while the checkpoint ships.
//!
//! Planted bug (`--plant early-release`, TESTING.md "Guest server / PoC"):
//! once the rig writes `early-release` to stdin (confirmed on stdout as
//! `armed <t>`), every epoch whose cut comes later is released right
//! after `cont` and never shipped, so its output leaves before any standby
//! holds the state that produced it; `gate.log` shows each such release
//! without an ack.
//!
//! stdout lines for the rig: `ready <epoch>` once the first checkpoint is
//! stored and released, `armed <t>`. Raw data:
//! `supervisor.log` (one `checkpoint::EpochRecord` line per epoch). Runs
//! until killed (the rig kills it with the primary); any error ends it.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use remus_harness::gate::Mark;
use remus_harness::text::now_ns;

use crate::checkpoint::{self, EpochRecord};
use crate::gate_io::Gate;
use crate::qmp::{self, Qmp};
use crate::rig::Result;

/// Effectively unlimited migration bandwidth (bytes/s; QEMU's own default
/// is 128 MiB/s). The VM is stopped during the save, so a throttle only
/// stretches the pause.
pub const MAX_BANDWIDTH: u64 = 1 << 40;
/// Bounds connecting to QEMU and to the receiver at the start.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Bounds one migration to the file; a stopped 128 MiB guest takes well
/// under a second.
const MIGRATE_TIMEOUT: Duration = Duration::from_secs(30);
/// `query-migrate` polling interval: adds at most this to the pause.
const POLL: Duration = Duration::from_micros(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    None,
    EarlyRelease,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// The primary VM's directory (its `supervisor.sock`).
    pub vm_dir: PathBuf,
    /// `gate.log` of the gate the rig installed and handed over.
    pub gate_log: PathBuf,
    /// The receiver on the standby's replication address.
    pub standby: SocketAddr,
    pub period: Duration,
    /// The checkpoint file on the primary's tmpfs; overwritten per epoch.
    pub file: PathBuf,
    /// `supervisor.log`.
    pub log: PathBuf,
    pub plant: Plant,
}

pub fn run(cfg: &Config) -> Result<()> {
    let mut qmp = connect_qmp(&cfg.vm_dir)?;
    let params = format!(
        r#"{{"execute": "migrate-set-parameters", "arguments": {{"max-bandwidth": {MAX_BANDWIDTH}}}}}"#
    );
    qmp.execute(&params)?;
    let migrate_params = qmp.execute(r#"{"execute": "query-migrate-parameters"}"#)?;
    let mut gate = Gate::attach(&cfg.gate_log, Vec::new())?;
    let mut link = connect_receiver(cfg.standby)?;
    let mut acks = BufReader::new(link.try_clone().map_err(|e| e.to_string())?);
    let mut log = OpenOptions::new()
        .append(true)
        .create_new(true)
        .open(&cfg.log)
        .map_err(|e| format!("{}: {e}", cfg.log.display()))?;
    let uri = format!("file:{}", opt_path(&cfg.file)?);
    write!(
        log,
        "remus-supervisor-log 1\nclock realtime\nperiod-ns {}\nplant {:?}\nuri {uri}\n\
         standby {}\nmigrate-parameters {}\n",
        cfg.period.as_nanos(),
        cfg.plant,
        cfg.standby,
        migrate_params.trim()
    )
    .map_err(|e| format!("supervisor log: {e}"))?;
    let planted = Arc::new(AtomicBool::new(false));
    if cfg.plant == Plant::EarlyRelease {
        watch_stdin(Arc::clone(&planted));
    }

    let start = Instant::now();
    let mut tick = 0;
    let mut first = true;
    loop {
        let (next, skipped) = checkpoint::next_tick(tick, start.elapsed(), cfg.period);
        tick = next;
        let due = start + cfg.period * u32::try_from(tick).map_err(|e| e.to_string())?;
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let mut r = cut(&mut qmp, &mut gate, &uri, &cfg.file)?;
        // Read once the guest is stopped: a frame produced after arming
        // belongs to this epoch or a later one, so it is never shipped.
        let early = planted.load(Ordering::SeqCst);
        r.skipped = skipped;
        if early {
            // Planted: the epoch's output leaves now; the state that
            // produced it is never shipped.
            r.released_t = now_ns();
            gate.release(r.epoch)?;
        } else {
            ship(&mut link, &mut acks, &cfg.file, &mut r)?;
            gate.mark(Mark::Ack, r.epoch)?;
            r.released_t = now_ns();
            gate.release(r.epoch)?;
        }
        log.write_all(r.line().as_bytes())
            .and_then(|()| log.flush())
            .map_err(|e| format!("supervisor log: {e}"))?;
        if first && !early {
            first = false;
            say(&format!("ready {}", r.epoch))?;
        }
    }
}

/// Stop, block, save the whole machine to `file`, resume. Returns the
/// epoch's record so far (shipping and release still to come).
fn cut(qmp: &mut Qmp, gate: &mut Gate, uri: &str, file: &Path) -> Result<EpochRecord> {
    let epoch = gate.filling();
    let stop_t = now_ns();
    qmp.execute(r#"{"execute": "stop"}"#)?;
    let stopped_t = now_ns();
    gate.mark(Mark::Stop, epoch)?;
    let blocked = gate.block()?;
    if blocked != epoch {
        return Err(format!("gate closed epoch {blocked}, expected {epoch}"));
    }
    let blocked_t = now_ns();
    let migrate_t = now_ns();
    qmp.execute(&format!(
        r#"{{"execute": "migrate", "arguments": {{"uri": "{uri}"}}}}"#
    ))?;
    let (completed_t, done) = wait_migrated(qmp, uri)?;
    let cont_t = gate.mark(Mark::Cont, epoch)?;
    qmp.execute(r#"{"execute": "cont"}"#)?;
    let resumed_t = now_ns();
    let bytes = std::fs::metadata(file)
        .map_err(|e| format!("{}: {e}", file.display()))?
        .len();
    Ok(EpochRecord {
        epoch,
        stop_t,
        stopped_t,
        blocked_t,
        migrate_t,
        completed_t,
        cont_t,
        resumed_t,
        bytes,
        qemu_total_ms: qmp::field_u64(&done, "total-time")?,
        qemu_downtime_ms: qmp::field_u64(&done, "downtime")?,
        ..EpochRecord::default()
    })
}

/// Poll until the migration is `completed` and the VM `postmigrate`
/// (QEMU sets the run state after the status, under the BQL; a `cont` in
/// between would be overridden). Returns when `completed` was first seen
/// and that `query-migrate` reply.
fn wait_migrated(qmp: &mut Qmp, uri: &str) -> Result<(u64, String)> {
    let deadline = Instant::now() + MIGRATE_TIMEOUT;
    let (t, reply) = loop {
        let q = qmp.execute(r#"{"execute": "query-migrate"}"#)?;
        match qmp::field(&q, "status")? {
            "completed" => break (now_ns(), q),
            "failed" | "cancelled" | "cancelling" => {
                return Err(format!("migration to {uri} ended: {q}"));
            }
            _ if Instant::now() > deadline => {
                return Err(format!(
                    "migration to {uri} not completed within {MIGRATE_TIMEOUT:?}: {q}"
                ));
            }
            _ => thread::sleep(POLL),
        }
    };
    loop {
        let s = qmp.execute(r#"{"execute": "query-status"}"#)?;
        match qmp::field(&s, "status")? {
            "postmigrate" => return Ok((t, reply)),
            "paused" | "finish-migrate" if Instant::now() <= deadline => thread::sleep(POLL),
            _ => return Err(format!("after the migration to {uri}: {s}")),
        }
    }
}

/// Send the checkpoint file and wait until the standby stored it.
fn ship(
    link: &mut TcpStream,
    acks: &mut BufReader<TcpStream>,
    file: &Path,
    r: &mut EpochRecord,
) -> Result<()> {
    let mut f = File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    link.write_all(checkpoint::header(r.epoch, r.bytes).as_bytes())
        .map_err(|e| format!("ship {}: {e}", r.epoch))?;
    let sent = io::copy(&mut f, link).map_err(|e| format!("ship {}: {e}", r.epoch))?;
    if sent != r.bytes {
        return Err(format!(
            "ship {}: sent {sent} bytes, the file had {}",
            r.epoch, r.bytes
        ));
    }
    r.shipped_t = Some(now_ns());
    let mut line = String::new();
    acks.read_line(&mut line)
        .map_err(|e| format!("ack of {}: {e}", r.epoch))?;
    checkpoint::check_ack(&line, r.epoch)?;
    r.acked_t = Some(now_ns());
    Ok(())
}

fn connect_qmp(vm_dir: &Path) -> Result<Qmp> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match Qmp::connect(
            vm_dir,
            qmp::SUPERVISOR_SOCKET,
            &vm_dir.join("supervisor-qmp.log"),
            "supervisor QMP",
        ) {
            Ok(q) => return Ok(q),
            Err(e) if Instant::now() > deadline => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn connect_receiver(addr: SocketAddr) -> Result<TcpStream> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match TcpStream::connect(addr) {
            Ok(s) => {
                s.set_nodelay(true).map_err(|e| e.to_string())?;
                return Ok(s);
            }
            Err(e) if Instant::now() > deadline => {
                return Err(format!("connect to the receiver at {addr}: {e}"));
            }
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Set `planted` once stdin says `early-release`. Anything else on stdin
/// is reported and ignored; end of input ends the watch.
fn watch_stdin(planted: Arc<AtomicBool>) {
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(|l| l.ok()) {
            if line.trim() == "early-release" {
                planted.store(true, Ordering::SeqCst);
                if let Err(e) = say(&format!("armed {}", now_ns())) {
                    eprintln!("remus-rig supervise: {e}");
                }
            } else {
                eprintln!("remus-rig supervise: ignoring stdin line '{line}'");
            }
        }
    });
}

fn say(line: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|e| format!("stdout: {e}"))
}

/// A path as a QEMU URI value: no commas or quotes, which would end or
/// break the JSON string or the option.
fn opt_path(p: &Path) -> Result<String> {
    let s = p
        .to_str()
        .ok_or_else(|| format!("{}: not UTF-8", p.display()))?;
    if s.contains([',', '"', '\\']) {
        return Err(format!("{s}: checkpoint paths must not contain , \" or \\"));
    }
    Ok(s.to_string())
}
