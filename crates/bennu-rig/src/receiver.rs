//! PoC-A standby side (`bennu-rig receive`): accepts the supervisor's
//! checkpoints over the replication link and publishes each one whole
//! (PRD invariant 3), then acknowledges it. Protocol: `checkpoint.rs`.
//!
//! Publication, per checkpoint of epoch E in the store directory:
//! stage into `ckpt-E.staging`, check its length, fsync, rename to
//! `ckpt-E`, point a fresh symlink at it and rename that over `current`,
//! fsync the directory, drop the previous checkpoint, then send `stored E`.
//! `current` is the single source of truth for what is promotable: it
//! always names a whole checkpoint, whatever point a kill hits. A staging
//! file left by a kill is never named by `current`.
//!
//! The store is a tmpfs in the rig (PRD decision 2: ACK means held in the
//! standby's memory); the fsyncs keep the code right on a real disk.
//!
//! PoC-A2 (`bennu-rig receive --ram FILE`, [`run_delta`]): delta batches
//! (`delta.rs`) for a resident standby QEMU whose guest RAM is the shared
//! file FILE. Per batch of epoch E: receive it whole into memory, check
//! length, CRC and that its parent is the generation held; decode its
//! pages if they came encoded (PoC-H: against the RAM file, which holds
//! the parent, the previous apply having ended); rebuild its
//! device state if it came as a delta and check that state's CRC; commit
//! it as `batch-E` (staging file, fsync, rename: the redo record, with the
//! whole device state); send `committed E`; then write its pages into the
//! RAM file and drop older batches, before reading the next batch. The ACK
//! means "the whole batch is committed in the standby's memory" (PRD
//! decision 2). A kill anywhere leaves the newest committed batch on
//! disk, and the RAM file holds either its parent with part of it applied
//! or all of it: [`redo_latest`] re-applies it (idempotent), which gives
//! exactly generation E. The device state stays in the batch file until
//! promotion loads it. A receiver whose own detector promotes (no crash
//! point, no archive) keeps the record in its memory instead ([`Held`]):
//! no file on the path to the ack, and no redo once the apply finished.
//!
//! PoC-F: `preship <E>` messages (`delta.rs`) carry pages of the epoch the
//! primary is filling. They are staged in memory, never written to the RAM
//! file or a committed record on their own, and folded under batch E when
//! it commits ([`delta::merge_staged`]): the redo record of E holds them,
//! so redo and promotion stay as they were, and a promotion before that
//! commit drops them with the process. `--plant preship-apply-early`
//! writes them into the RAM file on arrival instead (a bug: a promotion
//! mid-epoch then activates E-1 with pages of E in it, a torn generation).

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bennu_harness::text::now_ns;
use bennu_wire::crc32c::Crc32c;

use crate::checkpoint;
use crate::crashpoint::{self, CrashPoint};
use crate::delta;
use crate::detect;
use crate::end::End;
use crate::evlog::Sink;
use crate::journal;
use crate::promote;
use crate::qmp::Qmp;
use crate::rig::Result;

/// How one replication stream ended, as the receiver's main loop sees it.
#[derive(Debug, PartialEq, Eq)]
enum StreamEnd {
    /// A refused hello: it ends the receiver at once, detector or not.
    Refused(End),
    /// Anything else: with a detector, the detector decides.
    Ended(String),
}

impl From<String> for StreamEnd {
    fn from(e: String) -> StreamEnd {
        StreamEnd::Ended(e)
    }
}

impl From<&str> for StreamEnd {
    fn from(e: &str) -> StreamEnd {
        StreamEnd::Ended(e.to_string())
    }
}

/// Append one log line in a single write. The receiver's main loop and its
/// stdin thread append to the same log through their own handles, and
/// `writeln!` may split a line into several writes, which then interleave.
macro_rules! log_line {
    ($f:expr, $($a:tt)*) => {{
        let mut line = format!($($a)*);
        line.push('\n');
        $f.write_all(line.as_bytes())
    }};
}

/// Append one line to `log` through a handle of its own (another thread's
/// or a later step's), under the process's log policy ([`Sink`]).
pub(crate) fn append_line(log: &Path, line: &str) -> Result<()> {
    let mut f = Sink::append(log)?;
    log_line!(f, "{line}").map_err(|e| format!("{}: {e}", log.display()))
}

/// Name of the symlink naming the promotable checkpoint.
pub const CURRENT: &str = "current";

/// Serve one supervisor connection on `listen`, storing into `dir`; one
/// line per stored checkpoint in `log`. Prints `listening` on stdout once
/// bound. Returns when the supervisor closes the connection.
pub fn run(listen: SocketAddr, dir: &Path, log: &Path) -> Result<()> {
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    let mut log = Sink::create_new(log)?;
    log_line!(log, "bennu-receiver-log 1\nclock realtime\nlisten {listen}")
        .map_err(|e| format!("receiver log: {e}"))?;
    println!("listening {listen}");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let (stream, peer) = listener.accept().map_err(|e| format!("accept: {e}"))?;
    crate::tcpopt::tune_replication(std::os::fd::AsRawFd::as_raw_fd(&stream))?;
    let mut reply = stream.try_clone().map_err(|e| format!("{peer}: {e}"))?;
    let mut input = BufReader::new(stream);
    let mut last: Option<(u64, PathBuf)> = None;
    loop {
        let mut line = String::new();
        let n = input
            .read_line(&mut line)
            .map_err(|e| format!("{peer}: read header: {e}"))?;
        if n == 0 {
            log_line!(log, "{} closed {peer}", now_ns()).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let recv_t = now_ns();
        let (epoch, bytes) = checkpoint::parse_header(&line)?;
        if let Some((prev, _)) = &last
            && epoch <= *prev
        {
            return Err(format!(
                "checkpoint {epoch} after {prev}: epochs must go up"
            ));
        }
        let path = store(dir, epoch, bytes, &mut input)?;
        let stored_t = now_ns();
        if let Some((_, old)) = last.replace((epoch, path)) {
            fs::remove_file(&old).map_err(|e| format!("{}: {e}", old.display()))?;
        }
        reply
            .write_all(checkpoint::ack(epoch).as_bytes())
            .map_err(|e| format!("{peer}: ack {epoch}: {e}"))?;
        log_line!(
            log,
            "{stored_t} stored {epoch} bytes {bytes} recv-t {recv_t}"
        )
        .and_then(|()| log.flush())
        .map_err(|e| format!("receiver log: {e}"))?;
    }
}

/// Stage `bytes` from `input`, then publish them as `ckpt-<epoch>` under
/// `current`. Returns the published file.
fn store(dir: &Path, epoch: u64, bytes: u64, input: &mut impl Read) -> Result<PathBuf> {
    let name = checkpoint::stored_name(epoch);
    let staging = dir.join(format!("{name}.staging"));
    let published = dir.join(&name);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging)
        .map_err(|e| format!("{}: {e}", staging.display()))?;
    let got = io::copy(&mut input.take(bytes), &mut f)
        .map_err(|e| format!("checkpoint {epoch}: receive: {e}"))?;
    if got != bytes {
        return Err(format!(
            "checkpoint {epoch}: {got} of {bytes} bytes before the stream ended; \
             {} is not published",
            staging.display()
        ));
    }
    f.sync_all()
        .map_err(|e| format!("{}: fsync: {e}", staging.display()))?;
    fs::rename(&staging, &published).map_err(|e| format!("{}: {e}", published.display()))?;
    let link = dir.join(format!("{CURRENT}.staging"));
    symlink(&name, &link).map_err(|e| format!("{}: {e}", link.display()))?;
    fs::rename(&link, dir.join(CURRENT)).map_err(|e| format!("{}: {e}", link.display()))?;
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| format!("{}: fsync: {e}", dir.display()))?;
    Ok(published)
}

/// The promotable checkpoint in `dir`: its epoch and path, from `current`.
pub fn current(dir: &Path) -> Result<(u64, PathBuf)> {
    let link = dir.join(CURRENT);
    let target = fs::read_link(&link).map_err(|e| format!("{}: {e}", link.display()))?;
    let name = target
        .to_str()
        .ok_or_else(|| format!("{}: not UTF-8", link.display()))?;
    Ok((checkpoint::epoch_of_name(name)?, dir.join(name)))
}

/// PoC-A2: serve one supervisor connection of delta batches, applying
/// them to the RAM file `ram`, committing into `dir`. Prints `listening`
/// once bound; returns when the supervisor closes the connection.
/// `plant`: once stdin says `ack-before-publication` (the receiver logs
/// `armed <t>`), every later batch is acknowledged as soon as its header
/// arrives, then read and thrown away: the primary releases output whose
/// state no standby holds (TESTING.md "Guest server / PoC").
///
/// `crash_point` (test-only hook, `crashpoint.rs`): once stdin says
/// [`crashpoint::ARM`] (`<t> armed`), the next batch parks at the point and
/// logs `<t> held <point> epoch <E> parent <P>` until killed: after-commit
/// with the batch committed and applied and its ACK not sent; mid-apply
/// with the batch committed and the first half of its pages written
/// (`pages <written> of <n>` follows).
///
/// `detect`: the standby decides promotion itself
/// ([`Detect`], [`run_detector`]). From the detection on, no batch is
/// committed, applied or acknowledged: the old primary releases nothing
/// more. After promoting, the process exits 0; a closed connection does
/// not end it before that.
#[allow(clippy::too_many_arguments)]
pub fn run_delta(
    listen: SocketAddr,
    dir: &Path,
    ram: &Path,
    log: &Path,
    plant: bool,
    crash_point: Option<CrashPoint>,
    detect: Option<Detect>,
    preship_apply_early: bool,
    archive: Option<&Path>,
) -> std::result::Result<(), End> {
    if crash_point.is_some_and(|p| p.side() != crashpoint::Side::Receiver) {
        return Err("--crash-point: that point is the supervisor's".into());
    }
    fresh_store(dir)?;
    // The apply lock, held by the main loop from commit to applied, and
    // whether acks stopped: set once by the detector ([`stop_acks`]), never
    // cleared, so no ack follows a detection whatever the lock's holders.
    let apply = Arc::new(Mutex::new(Acks::new(
        detect.as_ref().map_or(1, |d| d.inflight),
    )));
    // The generation the standby holds (0: none yet).
    let held = Arc::new(AtomicU64::new(0));
    let armed = Arc::new(AtomicBool::new(false));
    let plant = crate::PLANTS && plant;
    let preship_apply_early = crate::PLANTS && preship_apply_early;
    if plant {
        watch_stdin(
            Arc::clone(&armed),
            log.to_path_buf(),
            "ack-before-publication",
        );
    }
    if crash_point.is_some() {
        watch_stdin(Arc::clone(&armed), log.to_path_buf(), crashpoint::ARM);
    }
    // PoC-J's plant: armed on its own flag, cleared once it fired.
    let reemit = Arc::new(AtomicBool::new(false));
    if crate::PLANTS && detect.as_ref().is_some_and(|d| d.plant_early_reemit) {
        watch_stdin(Arc::clone(&reemit), log.to_path_buf(), "early-reemit");
    }
    // Started before `listening`, so it holds every frame from the start.
    let ring = match &detect {
        Some(d) if d.journal => Some(journal::start(crate::topology::GUEST_MAC)?),
        _ => None,
    };
    if let Some(a) = archive {
        // A hard link per record: the log must share the store's file system.
        fs::create_dir_all(a).map_err(|e| format!("{}: {e}", a.display()))?;
    }
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    let log_path = log;
    let mut log = Sink::create_new(log)?;
    // Memory commit where only this process's detector promotes (see
    // [`Held`]); the store's files where anything else reads them.
    let memory = detect.is_some() && crash_point.is_none() && archive.is_none() && !plant;
    log_line!(
        log,
        "bennu-receiver-log 1\nclock realtime\nmode delta\nlisten {listen}\nram {}\ncommit {}",
        ram.display(),
        if memory { "memory" } else { "file" }
    )
    .map_err(|e| format!("receiver log: {e}"))?;
    let term = detect.as_ref().map(|d| d.witness.term);
    let lease_of = detect
        .as_ref()
        .map(|d| (d.witness.addr, d.witness.term, d.witness.node.clone()));
    let detector = detect
        .map(|d| {
            let shared = (Arc::clone(&apply), Arc::clone(&held), ring.clone());
            start_detector(d, dir, ram, log_path, shared)
        })
        .transpose()?;
    let ram_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(ram)
        .map_err(|e| format!("{}: {e}", ram.display()))?;
    println!("listening {listen}");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let served = serve(
        &listener,
        dir,
        &ram_file,
        &mut log,
        (plant, crash_point, &armed),
        preship_apply_early,
        &reemit,
        &apply,
        &held,
        archive,
        term,
        memory,
    );
    let served = match served {
        Err(StreamEnd::Refused(e)) => return Err(e),
        Err(StreamEnd::Ended(e)) => Err(e),
        Ok(()) => Ok(()),
    };
    let Some(detector) = detector else {
        return served.map_err(End::from);
    };
    // The replication stream ended (the primary died, went on without this
    // standby, or a protocol error): the detector decides a failover and
    // ends the process; meanwhile the witness's lease says whether the
    // primary went on under a later term ([`wait_lease_moved`]).
    let why = served.as_ref().err().map_or("closed", String::as_str);
    log_line!(log, "{} replication-ended {why}", now_ns()).map_err(|e| e.to_string())?;
    if let Err(e) = &served {
        eprintln!("bennu-rig receive: {e}; the detector decides");
    }
    let (addr, term, node) = lease_of.expect("a detector has a witness");
    wait_lease_moved(addr, term, &node, &detector, &mut log)
}

/// What the error of a standby that must be seeded again starts with
/// (TASK-0093): its generation predates output the primary released
/// under a later term, so it can never be promoted. `bennu-rig receive`
/// then exits [`RESYNC_EXIT`], for whatever starts standbys to start a
/// fresh one.
pub const RESYNC: &str = "resync-needed";
/// Exit status of a receiver that ended with [`RESYNC`].
pub const RESYNC_EXIT: u8 = 3;
use crate::timers::LEASE_POLL;

/// Whether a standby of `term` named `node` is behind `lease`: another
/// node holds a later term. Its own later term is its grant. Pure.
fn behind(lease: &crate::witness::Lease, term: u64, node: &str) -> bool {
    lease.term > term && lease.holder != node
}

/// A standby whose replication stream ended, the primary perhaps alive
/// (its heartbeats keep the detector from claiming): ask the witness's
/// lease every [`LEASE_POLL`]; once its term is past `term` and another
/// node holds it, log `resync-needed lease <T> <holder>` and end with
/// [`RESYNC`]. A lease this node holds is its own grant (the detector
/// promotes); a witness that does not answer changes nothing. Returns
/// only that way: the detector, deciding a failover, ends the process.
fn wait_lease_moved(
    addr: SocketAddr,
    term: u64,
    node: &str,
    detector: &std::thread::JoinHandle<()>,
    log: &mut Sink,
) -> std::result::Result<(), End> {
    loop {
        if detector.is_finished() {
            return Err("the detector ended without promoting".into());
        }
        if let Ok(l) = crate::witness::lease(addr, LEASE_POLL)
            && behind(&l, term, node)
        {
            log_line!(log, "{} {RESYNC} lease {} {}", now_ns(), l.term, l.holder)
                .map_err(|e| e.to_string())?;
            return Err(End::Resync(format!(
                "this standby knows term {term}, the witness's lease is {} held by {}",
                l.term, l.holder
            )));
        }
        std::thread::sleep(LEASE_POLL);
    }
}

/// What a refused hello's error starts with: it ends the receiver at once,
/// detector or not (a stale standby resyncs; it never waits on).
pub const HELLO_REFUSED: &str = "hello-refused";

/// The connection's first line: a hello judged against `term`
/// ([`delta::judge_hello`]), answered and logged (`hello <T> from <peer>`
/// or `hello-refused <why>`). A receiver without a term also takes a
/// stream that opens without one: that first line is returned, unread
/// by anything else. With a term, no hello is a refusal too.
fn greet(
    input: &mut impl BufRead,
    reply: &mut impl Write,
    term: Option<u64>,
    log: &mut Sink,
) -> std::result::Result<Option<String>, StreamEnd> {
    let mut line = String::new();
    input
        .read_line(&mut line)
        .map_err(|e| format!("read hello: {e}"))?;
    let judged = match delta::parse_hello(&line) {
        None if term.is_none() => return Ok(Some(line)),
        None => Err((false, format!("no hello, first line '{}'", line.trim_end()))),
        Some(t) => t
            .map_err(|e| (false, e))
            .and_then(|t| delta::judge_hello(term, t)),
    };
    match judged {
        Ok(t) => {
            reply
                .write_all(delta::hello(t).as_bytes())
                .map_err(|e| format!("hello reply: {e}"))?;
            log_line!(log, "{} hello {t}", now_ns()).map_err(|e| e.to_string())?;
            Ok(None)
        }
        Err((behind, why)) => {
            // Best effort: the sender may be gone already.
            let _ = reply.write_all(format!("refused {why}\n").as_bytes());
            log_line!(log, "{} {HELLO_REFUSED} {why}", now_ns()).map_err(|e| e.to_string())?;
            let why = format!("{HELLO_REFUSED} {why}");
            // A sender of a later term: this standby is behind released output.
            Err(StreamEnd::Refused(if behind {
                End::Resync(why)
            } else {
                End::Fatal(why)
            }))
        }
    }
}

/// Serve one supervisor connection of delta batches (see [`run_delta`]).
/// `plants`: the ack-before-publication plant, the crash-point hook and
/// their stdin flag; `apply_early`: PoC-F's planted early apply;
/// `reemit`: PoC-J's early-reemit plant, armed.
#[allow(clippy::too_many_arguments)]
fn serve(
    listener: &TcpListener,
    dir: &Path,
    ram_file: &File,
    log: &mut Sink,
    plants: (bool, Option<CrashPoint>, &AtomicBool),
    apply_early: bool,
    reemit: &AtomicBool,
    apply: &Mutex<Acks>,
    held_gen: &AtomicU64,
    archive: Option<&Path>,
    term: Option<u64>,
    memory: bool,
) -> std::result::Result<(), StreamEnd> {
    let (plant, crash_point, armed) = plants;
    let plant = crate::PLANTS && plant;
    let apply_early = crate::PLANTS && apply_early;
    let (stream, peer) = listener.accept().map_err(|e| format!("accept: {e}"))?;
    crate::tcpopt::tune_replication(std::os::fd::AsRawFd::as_raw_fd(&stream))?;
    let mut reply = stream.try_clone().map_err(|e| format!("{peer}: {e}"))?;
    let mut input = BufReader::new(stream);
    // Before anything reaches the RAM file or the store.
    let mut pending = greet(&mut input, &mut reply, term, log)?;
    let mut held = 0u64;
    // The device state of generation `held`: the base of the next delta.
    let mut held_dev: Arc<Vec<u8>> = Arc::default();
    // A batch's receive buffer, reused: the payload of a batch no longer
    // needed (memory commit: the record this batch replaces).
    let mut spare: Vec<u8> = Vec::new();
    // PoC-F: pages pre-shipped for epoch `staged_for`, newest version of
    // each, until that epoch's batch commits.
    let mut pre: std::collections::BTreeMap<u64, Vec<u8>> = Default::default();
    let mut staged_for = 0u64;
    loop {
        let line = match pending.take() {
            Some(l) => l,
            None => {
                let mut line = String::new();
                input
                    .read_line(&mut line)
                    .map_err(|e| format!("{peer}: read header: {e}"))?;
                line
            }
        };
        if line.is_empty() {
            log_line!(log, "{} closed {peer}", now_ns()).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let recv_t = now_ns();
        let hold = crash_point.filter(|_| armed.load(Ordering::SeqCst));
        if let Some(ph) = delta::Preship::parse(&line) {
            let ph = ph?;
            if ph.kind == delta::Loose::Seed {
                // Live seed: no generation yet, so nothing promotable to
                // tear; the first batch makes the file exact.
                if held != 0 || !pre.is_empty() {
                    return Err(format!(
                        "seed pass {}: this standby holds generation {held} already",
                        ph.epoch
                    )
                    .into());
                }
                let mut payload = vec![0u8; ph.payload_len()?];
                input
                    .read_exact(&mut payload)
                    .map_err(|e| format!("seed pass {}: receive: {e}", ph.epoch))?;
                let pages = delta::decode_preship(&ph, &payload)?;
                write_seed(ram_file, &pages).map_err(|e| format!("seed pass {}: {e}", ph.epoch))?;
                log_line!(
                    log,
                    "{} seed {} pages {} bytes {} recv-t {recv_t}",
                    now_ns(),
                    ph.epoch,
                    ph.pages,
                    line.len() + payload.len()
                )
                .map_err(|e| format!("receiver log: {e}"))?;
                continue;
            }
            if ph.epoch <= held || (!pre.is_empty() && ph.epoch != staged_for) {
                return Err(format!(
                    "preship {}: this standby holds generation {held} and stages epoch \
                     {staged_for} ({} pages)",
                    ph.epoch,
                    pre.len()
                )
                .into());
            }
            let mut payload = vec![0u8; ph.payload_len()?];
            input
                .read_exact(&mut payload)
                .map_err(|e| format!("preship {}: receive: {e}", ph.epoch))?;
            let pages = delta::decode_preship(&ph, &payload)?;
            if apply_early {
                // Planted: into the RAM file before epoch E commits.
                use std::os::unix::fs::FileExt;
                for (p, d) in &pages {
                    ram_file
                        .write_all_at(d, p * delta::PAGE as u64)
                        .map_err(|e| format!("preship {}: write: {e}", ph.epoch))?;
                }
            }
            staged_for = ph.epoch;
            for (p, d) in pages {
                pre.insert(p, d.to_vec());
            }
            log_line!(
                log,
                "{recv_t} preship {} pages {} bytes {} staged-pages {}{}",
                ph.epoch,
                ph.pages,
                line.len() + payload.len(),
                pre.len(),
                if apply_early { " planted-applied" } else { "" }
            )
            .map_err(|e| format!("receiver log: {e}"))?;
            if hold == Some(CrashPoint::MidPreship) && ph.pages > 0 {
                hold_at(
                    log,
                    &crashpoint::held_line(CrashPoint::MidPreship, ph.epoch, held),
                );
            }
            continue;
        }
        let h = delta::Header::parse(&line)?;
        if plant && armed.load(Ordering::SeqCst) {
            // Planted: ACK first, publish never.
            reply
                .write_all(delta::ack(h.epoch).as_bytes())
                .map_err(|e| format!("{peer}: ack {}: {e}", h.epoch))?;
            let mut payload = vec![0u8; h.payload_len()?];
            input
                .read_exact(&mut payload)
                .map_err(|e| format!("batch {}: receive: {e}", h.epoch))?;
            log_line!(log, "{} planted-ack-before-publication {}", recv_t, h.epoch)
                .and_then(|()| log.flush())
                .map_err(|e| format!("receiver log: {e}"))?;
            continue;
        }
        if h.parent != held || h.epoch <= held {
            return Err(format!(
                "batch {} with parent {}: this standby holds generation {held}",
                h.epoch, h.parent
            )
            .into());
        }
        let mut payload = std::mem::take(&mut spare);
        payload.resize(h.payload_len()?, 0);
        input
            .read_exact(&mut payload)
            .map_err(|e| format!("batch {}: receive: {e}", h.epoch))?;
        let received_t = now_ns();
        let enc = h.enc;
        // PoC-H: decoded against the RAM file, which holds the parent
        // (the apply of the parent ended before this batch was read).
        let (h, payload) = if h.enc == delta::Encoding::Raw {
            (h, payload)
        } else {
            delta::decode(&h, &payload)?;
            delta::decode_pages(&h, &payload, |p, buf| {
                use std::os::unix::fs::FileExt;
                let off = p * delta::PAGE as u64;
                ram_file
                    .read_exact_at(buf, off)
                    .map_err(|e| format!("base page {off:#x}: {e}"))
            })?
        };
        let decoded_t = now_ns();
        // PoC-F: the staged pages of E go into E's redo record, under the
        // batch's own (newer) versions.
        let preshipped = pre.len();
        let (h, payload) = if pre.is_empty() {
            (h, payload)
        } else if staged_for != h.epoch {
            return Err(format!(
                "batch {}: {} pages staged for epoch {staged_for}",
                h.epoch,
                pre.len()
            )
            .into());
        } else {
            delta::merge_staged(&h, &payload, &pre)?
        };
        let payload = Arc::new(payload);
        let (batch, prefix) = delta::decode_keeping_prefix(&h, &payload)?;
        let dev = Arc::new(rebuild_dev(&h, batch.blob, &held_dev)?);
        // Before commit: a committed batch that cannot apply would leave no
        // promotable generation.
        fits(&batch, ram_file)?;
        let mut acks = apply.lock().map_err(|e| format!("apply lock: {e}"))?;
        let checked_t = now_ns();
        if acks.stopped {
            // The detector fired: this standby may be promoted and running
            // on the RAM file, so the old primary's batch is not applied.
            log_line!(log, "{} refused {} acks-stopped", now_ns(), h.epoch)
                .and_then(|()| log.flush())
                .map_err(|e| format!("receiver log: {e}"))?;
            return Err(format!(
                "batch {}: acks stopped by the detector, not committed",
                h.epoch
            )
            .into());
        }
        if hold == Some(CrashPoint::AckBeforeCommit) {
            // Planted: the ACK leaves before the redo record exists.
            let acked_t = now_ns();
            reply
                .write_all(delta::ack(h.epoch).as_bytes())
                .map_err(|e| format!("{peer}: ack {}: {e}", h.epoch))?;
            hold_at(
                log,
                &format!(
                    "{} acked-t {acked_t}",
                    crashpoint::held_line(CrashPoint::AckBeforeCommit, h.epoch, h.parent)
                ),
            );
        }
        if !batch.blocks.is_empty() {
            // The seed's, or all of them again after a guest reset rewrote
            // them; the newest kept for promotion. Replaced before the
            // commit: a primary lost in between leaves E-1 with E's blocks
            // (equal unless something other than a reset rewrote them).
            write_whole(dir, BLOCKS, &[batch.blocks])?;
        }
        // Memory commit (the detector's path): the record is this batch,
        // kept under the apply lock for the detector's promotion; no file.
        let record = if memory {
            let old = acks.held.replace(Held {
                header: h.clone(),
                payload: Arc::clone(&payload),
                dev: Arc::clone(&dev),
                applied: false,
            });
            if let Some(v) = old.and_then(|o| Arc::try_unwrap(o.payload).ok()) {
                spare = v;
            }
            None
        } else {
            Some(commit(dir, &h, &payload, prefix, &dev)?)
        };
        let committed_t = now_ns();
        held = h.epoch;
        held_gen.store(held, Ordering::SeqCst);
        if crate::PLANTS && !batch.frames.is_empty() && reemit.swap(false, Ordering::SeqCst) {
            // Planted: emits while the primary holds authority, before
            // this ack lets the primary release the same frames.
            let n = reemit_frames(batch.frames)?;
            log_line!(
                log,
                "{} planted-early-reemit {} frames {n}",
                now_ns(),
                h.epoch
            )
            .and_then(|()| log.flush())
            .map_err(|e| format!("receiver log: {e}"))?;
        }
        if hold == Some(CrashPoint::AfterCommit) {
            hold_at(
                log,
                &crashpoint::held_line(CrashPoint::AfterCommit, h.epoch, h.parent),
            );
        }
        // The ACK: the batch survives the primary's loss from here on
        // (PRD decision 2); the apply below is a redo promotion repeats.
        let acked_t = now_ns();
        reply
            .write_all(delta::ack(h.epoch).as_bytes())
            .map_err(|e| format!("{peer}: ack {}: {e}", h.epoch))?;
        acks.commits.push(h.epoch, acked_t);
        // Staging memory at the commit: this batch (decoded, as committed)
        // plus the later batches already waiting on the link (PoC-G).
        let staged = payload.len() as u64 + input.buffer().len() as u64 + queued(input.get_ref());
        log_line!(
            log,
            "{acked_t} committed {} pages {} blob {} dev {} recv-t {recv_t} received-t \
             {received_t} committed-t {committed_t} decoded-t {decoded_t} checked-t {checked_t} enc {} staged {staged} \
             preshipped {preshipped}",
            h.epoch,
            h.pages,
            h.blob,
            h.dev.word(),
            enc.word()
        )
        .and_then(|()| log.flush())
        .map_err(|e| format!("receiver log: {e}"))?;
        if let Some(a) = archive {
            // PoC-I: after the ACK, so the output commit waits on nothing
            // the log does (`archive.rs`).
            let t0 = now_ns();
            let name = a.join(delta::batch_name(h.epoch));
            let record = record.as_ref().ok_or("the archive needs a file commit")?;
            fs::hard_link(record, &name).map_err(|e| format!("{}: {e}", name.display()))?;
            let t1 = now_ns();
            log_line!(log, "{t1} archived {} ns {}", h.epoch, t1 - t0)
                .map_err(|e| format!("receiver log: {e}"))?;
        }
        if hold == Some(CrashPoint::MidApply) {
            let n = batch.pages.len();
            apply_writes(&batch, ram_file, n / 2)?;
            hold_at(
                log,
                &format!(
                    "{} pages {} of {n}",
                    crashpoint::held_line(CrashPoint::MidApply, h.epoch, h.parent),
                    n / 2
                ),
            );
        }
        apply_file(&batch, ram_file)?;
        if let Some(r) = acks.held.as_mut() {
            r.applied = true;
        } else {
            drop_older(dir, h.epoch)?;
        }
        held_dev = dev;
        pre.clear();
        drop(batch);
        if let Ok(v) = Arc::try_unwrap(payload) {
            spare = v;
        }
        log_line!(log, "{} applied {}", now_ns(), h.epoch)
            .and_then(|()| log.flush())
            .map_err(|e| format!("receiver log: {e}"))?;
    }
}

/// The whole device state of batch `h` from its section `blob`: as is, or
/// rebuilt from a delta against `base` (the parent's), checked against the
/// header's CRC. Pure.
fn rebuild_dev(h: &delta::Header, blob: &[u8], base: &[u8]) -> Result<Vec<u8>> {
    let dev = match h.dev {
        delta::Dev::Raw => blob.to_vec(),
        delta::Dev::Xor => {
            crate::devdelta::decode(blob, base).map_err(|e| format!("batch {}: {e}", h.epoch))?
        }
    };
    let crc = bennu_wire::crc32c::crc32c(&dev);
    if crc != h.dev_crc {
        return Err(format!(
            "batch {}: device state ({}, against parent {}): crc32c {crc:08x}, the header says \
             {:08x}",
            h.epoch,
            h.dev.word(),
            h.parent,
            h.dev_crc
        ));
    }
    Ok(dev)
}

/// A receiver starts on a store without records: a committed
/// batch left by an earlier receiver would look current under a new
/// term. The name of the first one found is the error. Files other than
/// records (the RAM file on the same tmpfs) are no concern of the store.
fn fresh_store(dir: &Path) -> Result<()> {
    let rd = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in rd {
        let name = e
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .file_name();
        let name = name.to_string_lossy();
        if delta::epoch_of_batch_name(name.trim_end_matches(".staging")).is_some()
            || name == CURRENT
        {
            return Err(format!(
                "{}: holds '{name}' of an earlier receiver; a standby starts on an empty store",
                dir.display()
            ));
        }
    }
    Ok(())
}

/// Failure detection on the standby (`bennu-rig receive --heartbeat`).
pub struct Detect {
    /// Bound to the standby's replication address before `listening`.
    pub sock: UdpSocket,
    pub timeout: Duration,
    /// The standby QEMU's directory: the detector promotes through its
    /// spare QMP socket ([`crate::qmp::SUPERVISOR_SOCKET`]), the rig keeps
    /// the main one.
    pub vm_dir: PathBuf,
    /// Planted: promote first and claim after, so the standby serves
    /// before the witness fenced the primary (`promote-before-grant`).
    pub plant_promote_first: bool,
    /// Planted: on a stale-term refusal, take the lease's term and claim
    /// on with it instead of ending (`adopt-term`): a stale generation
    /// promoted once the primary dies (TASK-0136).
    pub plant_adopt_term: bool,
    /// Promote only once this witness granted the next term
    /// (`witness.rs`): never on the detection alone (TASK-0092).
    pub witness: Witness,
    /// PoC-J (`journal.rs`): journal the client's frames from the journal
    /// link; after the grant and the promotion, re-emit the promoted
    /// epoch's held frames and inject the journaled ones.
    pub journal: bool,
    /// Planted (PoC-J): once stdin says `early-reemit`, the next committed
    /// batch that carries frames has them re-emitted at once, before its
    /// ack: a standby emitting while the primary holds authority.
    pub plant_early_reemit: bool,
    /// PoC-G: batches the primary keeps in flight (the journal replays
    /// from the ack of the promoted epoch's K-th ancestor).
    pub inflight: u64,
    /// Ends the process once the detector ended (promoted, or not): the
    /// caller's one map from [`End`] to an exit status.
    pub exit: fn(std::result::Result<(), End>) -> !,
    /// Confirm a timeout with one ICMP echo to the primary before asking
    /// the witness: an answer re-arms the timeout while the primary was
    /// heard within [`detect::SILENT_BOUND`] (`probe.rs`), so a sender
    /// stall that silenced both heartbeats is not put to the witness.
    pub probe: Option<crate::probe::Probe>,
    /// Save the loaded device state back at promotion
    /// ([`promote::RESAVE`]): only where a device-state compare follows.
    pub resave: bool,
    /// TASK-0116, test only: a copy of the promoted generation (the RAM
    /// file after the redo, before the load), for the rejoin falsifier.
    pub keep_generation: Option<PathBuf>,
    /// TASK-0116: start dirty tracking at promotion, before the load, so
    /// a delta rejoin knows what changed since the generation.
    pub track: bool,
}

/// The witness a detector must ask before it promotes.
pub struct Witness {
    pub addr: SocketAddr,
    /// The term this standby knows: the one the primary it replicates
    /// from serves under. It claims `term + 1` by carrying `term`.
    pub term: u64,
    /// This standby's name in the witness's lease.
    pub node: String,
    /// Its client uplink, whose carrier each claim carries (TASK-0132:
    /// the witness grants another node's term only with it up).
    pub uplink: Option<String>,
}

impl Witness {
    /// The uplink's carrier now, as a claim carries it; unreadable is
    /// down (said on stderr).
    fn uplink_now(&self) -> Option<bool> {
        self.uplink.as_deref().map(|i| {
            crate::uplink::carrier(i).unwrap_or_else(|e| {
                eprintln!("bennu-rig receive: {e}");
                false
            })
        })
    }

    fn claim(&self, term: u64) -> Result<crate::witness::Reply> {
        crate::witness::claim(
            self.addr,
            term,
            &self.node,
            self.uplink_now(),
            crate::witness::FENCE_TIMEOUT * 2,
        )
    }
}

/// Pause between two claims the witness did not grant.
const CLAIM_RETRY: Duration = Duration::from_millis(100);

/// Ask `w` for the next term until it grants it, logging every answer
/// (the promote-before-grant plant, which claims after promoting).
fn claim_until_granted(w: &Witness, log: &Path) -> Result<u64> {
    loop {
        let r = w.claim(w.term);
        match r {
            Ok(crate::witness::Reply::Granted(t)) => {
                append(log, &format!("granted {t} by {}", w.addr))?;
                return Ok(t);
            }
            Ok(crate::witness::Reply::Refused(why)) => {
                append(log, &format!("claim-refused {} {why}", w.term))?;
            }
            Err(e) => {
                append(log, &format!("claim-failed {} {e}", w.term))?;
            }
        }
        std::thread::sleep(CLAIM_RETRY);
    }
}

/// What the detector shares with the main loop: the apply lock, the held
/// generation, and the journal's ring (PoC-J).
type Shared = (
    Arc<Mutex<Acks>>,
    Arc<AtomicU64>,
    Option<Arc<Mutex<journal::Ring>>>,
);

/// Connect to the standby QEMU, then run [`run_detector`] on its own
/// thread. It ends the process through [`Detect::exit`].
fn start_detector(
    d: Detect,
    dir: &Path,
    ram: &Path,
    log: &Path,
    (apply, held, ring): Shared,
) -> Result<std::thread::JoinHandle<()>> {
    let qmp = Qmp::connect(
        &d.vm_dir,
        crate::qmp::SUPERVISOR_SOCKET,
        &d.vm_dir.join("qmp-detector.log"),
        "standby QEMU (detector)",
    )?;
    let (dir, ram, log) = (dir.to_path_buf(), ram.to_path_buf(), log.to_path_buf());
    let rt = crate::rtprio::from_env()?;
    let h = crate::rtprio::spawn("detector", rt, move || {
        (d.exit)(run_detector(
            &d,
            qmp,
            &dir,
            &ram,
            &log,
            (&apply, &held),
            ring,
        ));
    })?;
    if let Some(p) = rt {
        eprintln!("bennu-rig receive: detector thread SCHED_FIFO {p}");
    }
    Ok(h)
}

/// Wait until the primary stops making progress while a generation is
/// held (`detect.rs`: heartbeats stop, or a heartbeat reports QEMU hung),
/// then ask the witness for the next term while still applying (PRD
/// decision 15): the witness grants only if it has not heard the primary
/// either. A refusal or no answer leaves this standby applying and acking
/// as if no timeout had passed; after a refusal it asks again once the
/// witness's own timeout can have run out, unless a heartbeat came. On
/// the grant (the primary is fenced by then): stop acks for good
/// ([`stop_acks`]), log `detected`, prepare the promotion
/// ([`promote::prepare_resident`]), `cont`, with a journal re-emit and
/// inject ([`after_promotion`]), and log `self-promoted`.
fn run_detector(
    d: &Detect,
    mut qmp: Qmp,
    dir: &Path,
    ram: &Path,
    log: &Path,
    (apply, held): (&Mutex<Acks>, &AtomicU64),
    ring: Option<Arc<Mutex<journal::Ring>>>,
) -> std::result::Result<(), End> {
    let mut last: Option<detect::Heard> = None;
    let mut gaps = detect::Gaps::default();
    let mut buf = [0u8; 128];
    let timeout_ms = u64::try_from(d.timeout.as_millis()).map_err(|e| e.to_string())?;
    let timeout_ns = timeout_ms * 1_000_000;
    // A refused claim re-arms the timeout (`armed`): from when the
    // witness last heard the primary, so the next ask comes when the
    // witness's own timeout can have passed. `last` keeps the heartbeat
    // itself, so `detected` names the true last one.
    let mut armed = 0u64;
    let mut probe_seq = 0u16;
    // The probe sent ahead of this timeout's expiry (TASK-0159): its
    // answer, or its absence, is known when the timeout passes.
    let mut early: Option<Early> = None;
    // The term claims carry: the witness term this standby knows.
    let mut term = d.witness.term;
    let (heard, cause) = loop {
        let now = now_ns();
        // A hung QEMU under a live supervisor, or a gone one (asked at
        // once). Judged only once a generation is held: the seed's cut
        // holds QEMU's main loop for as long as it copies all of RAM.
        let stalled = last
            .filter(detect::qemu_stalled)
            .filter(|_| held.load(Ordering::SeqCst) > 0 && now >= armed.saturating_add(timeout_ns));
        let ask = if let Some(h) = stalled {
            let gone = detect::qemu_gone(&h);
            Some((
                h,
                if gone {
                    detect::Cause::QemuGone
                } else {
                    detect::Cause::QemuStalled
                },
            ))
        } else {
            let timed = last.map(|h| detect::Heard {
                recv_t: h.recv_t.max(armed),
                ..h
            });
            let window = timed.map(|h| h.recv_t);
            match detect::next(timed, now, timeout_ns) {
                detect::Next::WaitFirst => {
                    wait_heartbeat(d, None, &mut buf, &mut last, &mut gaps, log)?;
                    None
                }
                detect::Next::Wait(ns) => {
                    let lead = u64::try_from(detect::PROBE_DEADLINE.as_nanos()).unwrap_or(u64::MAX);
                    let ns = match (&d.probe, window) {
                        // Wake when the probe is due.
                        (Some(_), _) if ns > lead => ns - lead,
                        (Some(p), Some(w)) if early.is_none_or(|e| e.window != w) => {
                            probe_seq = probe_seq.wrapping_add(1);
                            let sent = p.send(probe_seq)?;
                            early = Some(Early {
                                window: w,
                                seq: probe_seq,
                                sent,
                            });
                            ns
                        }
                        _ => ns,
                    };
                    let wait = Some(Duration::from_nanos(ns));
                    wait_heartbeat(d, wait, &mut buf, &mut last, &mut gaps, log)?;
                    None
                }
                detect::Next::Expired => {
                    let h = last.expect("expired after a heartbeat");
                    // Heartbeats that arrived while this thread waited for
                    // a CPU are still in the socket: the primary was heard,
                    // the detector was late. Expire only on an empty socket.
                    if let Some(late) = drain_heartbeats(&d.sock, &mut buf)? {
                        append(log, &detect::render_late(&h, &late))?;
                        last = Some(detect::newest(last, late));
                        None
                    } else {
                        let sent = early.take().filter(|e| Some(e.window) == window);
                        match probe_first(d, &h, sent, &mut probe_seq, log)? {
                            Probed::Answered => {
                                armed = now_ns();
                                None
                            }
                            // After the drain and the probe: a sender stall
                            // during the seed is ridden out like any other.
                            Probed::Suspect(_) if held.load(Ordering::SeqCst) == 0 => {
                                return Err(format!(
                                    "no heartbeat since {} ({timeout_ms} ms) and no generation \
                                     held: nothing to promote",
                                    h.recv_t
                                )
                                .into());
                            }
                            Probed::Suspect(cause) => Some((h, cause)),
                        }
                    }
                }
            }
        };
        let Some((h, cause)) = ask else { continue };
        if crate::PLANTS && d.plant_promote_first {
            break (h, cause);
        }
        // Still applying: a refusal leaves the primary served exactly as
        // if no timeout had passed.
        append(log, &detect::render_suspected(&h, timeout_ms, cause))?;
        match claim_once(&d.witness, term, log)? {
            Asked::Granted => break (h, cause),
            Asked::Refused(age) => {
                let age = age.map_or(0, |a| u64::try_from(a.as_nanos()).unwrap_or(u64::MAX));
                armed = now_ns().saturating_sub(age);
            }
            Asked::Stale(lease) if crate::PLANTS && d.plant_adopt_term => {
                // Planted: carry the lease's term as if resynced, while the
                // RAM file holds the old generation.
                append(log, &format!("planted-adopt-term {lease}"))?;
                term = lease;
                armed = now_ns();
            }
            Asked::Stale(lease) => {
                // The primary served on under a later term (or another
                // node holds it): this generation predates released
                // output. Never promote it; end, to be seeded again.
                append(log, &format!("{RESYNC} lease {lease}"))?;
                return Err(End::Resync(format!(
                    "refused stale-term, this standby knows term {term}, the witness's lease is \
                     at {lease}"
                )));
            }
            Asked::NoAnswer => armed = now_ns(),
        }
    };
    let (commits, record) = stop_acks(apply)?;
    let detected_t = append(log, &detect::render_detected(&heard, timeout_ms, cause))?;
    let (inflight, resave) = (d.inflight, d.resave);
    let (keep, track) = (d.keep_generation.as_deref(), d.track);
    let start = ("split-detect-ms", detected_t);
    let p = std::thread::scope(|s| {
        // PoC-J: the re-emit is read and parsed while the promotion runs,
        // off the path to the first frame.
        let reemit = ring
            .is_some()
            .then(|| s.spawn(|| prepare_reemit(dir, record.as_ref(), &commits, inflight)));
        // Acks stopped after the grant, so the newest committed batch is
        // final. Planted: prepared and continued before any claim.
        let loaded = promote::prepare_resident(
            &mut qmp,
            dir,
            record.as_ref(),
            ram,
            log,
            true,
            keep,
            track,
            resave,
            start,
        )?;
        let p = promote::cont(&mut qmp, loaded, |_| Ok(now_ns()))?;
        if let (Some(ring), Some(r)) = (&ring, reemit) {
            let r = r.join().map_err(|_| "re-emit preparation panicked")??;
            after_promotion(r, p.epoch, log, ring)?;
        }
        Ok::<_, String>(p)
    })?;
    append(log, &detect::render_self_promoted(&p))?;
    if crate::PLANTS && d.plant_promote_first {
        // Planted: the claim, and so the fence, only after the promotion.
        claim_until_granted(&d.witness, log)?;
    }
    Ok(())
}

/// Wait up to `wait` (`None`: for good) for a heartbeat; a heard one
/// becomes `last`, with the gaps logged once per window.
fn wait_heartbeat(
    d: &Detect,
    wait: Option<Duration>,
    buf: &mut [u8],
    last: &mut Option<detect::Heard>,
    gaps: &mut detect::Gaps,
    log: &Path,
) -> Result<()> {
    d.sock
        .set_read_timeout(wait)
        .map_err(|e| format!("heartbeat socket: {e}"))?;
    match d.sock.recv(buf) {
        Ok(n) => {
            let Some(h) = heard(&buf[..n]) else {
                return Ok(());
            };
            if let Some(line) = last.and_then(|p| gaps.add(&p, &h)) {
                append(log, &line)?;
            }
            *last = Some(detect::newest(*last, h));
            Ok(())
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Ok(())
        }
        Err(e) => Err(format!("heartbeat socket: {e}")),
    }
}

/// What the probe says about a timeout after heartbeat `h`.
enum Probed {
    /// The primary's kernel answered within the silent bound: not put to
    /// the witness; the timeout re-arms.
    Answered,
    /// Put it to the witness, for this cause.
    Suspect(detect::Cause),
}

/// A probe sent [`detect::PROBE_DEADLINE`] before the timeout of the
/// window starting at `window` (the last heartbeat's or the re-arm's
/// stamp) expires.
#[derive(Debug, Clone, Copy)]
struct Early {
    window: u64,
    seq: u16,
    sent: std::time::Instant,
}

/// The probe step of a timeout ([`Detect::probe`]), logged. Without a
/// probe every timeout is put to the witness. `early`: the probe already
/// sent ahead of the expiry (TASK-0159), so its answer is known now
/// instead of a deadline later; else one is sent now.
fn probe_first(
    d: &Detect,
    h: &detect::Heard,
    early: Option<Early>,
    seq: &mut u16,
    log: &Path,
) -> Result<Probed> {
    let Some(p) = &d.probe else {
        return Ok(Probed::Suspect(detect::Cause::Silent));
    };
    if !detect::may_refuse(h, now_ns()) {
        return Ok(Probed::Suspect(detect::Cause::SilentBound));
    }
    let rtt = match early {
        Some(e) => {
            *seq = e.seq;
            p.reply(e.seq, e.sent, detect::PROBE_DEADLINE)?
        }
        None => {
            *seq = seq.wrapping_add(1);
            p.echo(*seq, detect::PROBE_DEADLINE)?
        }
    };
    let us = rtt.map(|r| r.as_micros());
    append(log, &detect::render_probe(h, *seq, us))?;
    Ok(match rtt {
        Some(_) => Probed::Answered,
        None => Probed::Suspect(detect::Cause::Silent),
    })
}

/// The witness's answer to one claim.
enum Asked {
    Granted,
    /// Refused; with the holder's last-heard age if the witness heard it.
    Refused(Option<Duration>),
    /// Refused stale-term: the witness's lease is at this term, past the
    /// one this standby knows.
    Stale(u64),
    NoAnswer,
}

/// One claim of the next term, its answer logged (`granted`,
/// `claim-refused`, `claim-failed`).
fn claim_once(w: &Witness, term: u64, log: &Path) -> Result<Asked> {
    match w.claim(term) {
        Ok(crate::witness::Reply::Granted(t)) => {
            append(log, &format!("granted {t} by {}", w.addr))?;
            Ok(Asked::Granted)
        }
        Ok(crate::witness::Reply::Refused(why)) => {
            append(log, &format!("claim-refused {term} {why}"))?;
            Ok(match why.stale_lease {
                Some(lease) => Asked::Stale(lease),
                None => Asked::Refused(why.holder_age),
            })
        }
        Err(e) => {
            append(log, &format!("claim-failed {term} {e}"))?;
            Ok(Asked::NoAnswer)
        }
    }
}

/// The heartbeat in `datagram`, heard now; anything else that reaches the
/// port (a scan, a stray sender) is reported and ignored: it is neither a
/// sign of life nor a reason to end the watch.
fn heard(datagram: &[u8]) -> Option<detect::Heard> {
    match detect::parse(datagram) {
        Ok(beat) => Some(detect::Heard::new(beat, now_ns())),
        Err(e) => {
            eprintln!("bennu-rig receive: detector: ignored on the heartbeat port: {e}");
            None
        }
    }
}

/// The newest heartbeat waiting in `sock`, read without blocking, with
/// the time it was read as its `recv_t`; `None` if none waits.
fn drain_heartbeats(sock: &UdpSocket, buf: &mut [u8]) -> Result<Option<detect::Heard>> {
    sock.set_nonblocking(true)
        .map_err(|e| format!("heartbeat socket: {e}"))?;
    let mut newest = None;
    let r = loop {
        match sock.recv(buf) {
            Ok(n) => {
                newest = heard(&buf[..n])
                    .map(|h| detect::newest(newest, h))
                    .or(newest)
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break Ok(newest),
            Err(e) => break Err(format!("heartbeat socket: {e}")),
        }
    };
    sock.set_nonblocking(false)
        .map_err(|e| format!("heartbeat socket: {e}"))?;
    r
}

/// Stop acks for good: waits for a commit or apply in progress (the
/// lock), then sets the flag the main loop checks under it. From the
/// return on, no batch is committed, applied or acked, however long the
/// caller lives. Returns the commits acked until then, now final.
fn stop_acks(apply: &Mutex<Acks>) -> Result<(journal::Commits, Option<Held>)> {
    let mut a = apply.lock().map_err(|e| format!("apply lock: {e}"))?;
    a.stopped = true;
    Ok((a.commits.clone(), a.held.clone()))
}

/// What the apply lock guards besides the apply itself: whether acks
/// stopped, and the newest commits acked (the replay bound's input).
struct Acks {
    stopped: bool,
    commits: journal::Commits,
    /// Memory commit: the newest committed batch (`None` with a file
    /// commit, whose record is `batch-E` in the store).
    held: Option<Held>,
}

impl Acks {
    /// For up to `inflight` batches in flight.
    fn new(inflight: u64) -> Acks {
        Acks {
            stopped: false,
            commits: journal::Commits::new(inflight),
            held: None,
        }
    }
}

/// The redo record of a memory commit: the batch as received (pages raw)
/// and its whole device state. Only the receiver's own detector promotes
/// from it, so it lives as long as the process: a receiver that dies
/// loses the standby, as a standby host's loss would (PRD decision 2:
/// an ack survives the primary's loss, not the standby's). Paths that
/// promote from the store after the receiver stopped, crash points and
/// the archive commit to files instead.
#[derive(Clone)]
pub struct Held {
    pub header: delta::Header,
    pub payload: Arc<Vec<u8>>,
    pub dev: Arc<Vec<u8>>,
    /// The pages are in the RAM file: promotion need not redo them.
    pub applied: bool,
}

impl Held {
    /// Bytes of the record as a file commit would write it.
    pub fn bytes(&self) -> u64 {
        (self.payload.len() + self.dev.len()) as u64 - self.header.blob
            + self.header.line().len() as u64
    }
}

/// Promotion from a memory commit (see [`Held`]): redo its pages unless
/// the apply finished, write its device state to `dev-<E>` in `dir` for
/// the load, and log `activated <E>` (`redo-skipped` when applied).
pub fn activate_held(h: &Held, dir: &Path, ram: &Path, log: &Path) -> Result<(u64, PathBuf)> {
    let epoch = h.header.epoch;
    if !h.applied {
        let ram_file = OpenOptions::new()
            .write(true)
            .open(ram)
            .map_err(|e| format!("{}: {e}", ram.display()))?;
        apply_file(&delta::layout(&h.header, &h.payload)?, &ram_file)?;
    }
    let dev = dir.join(format!("dev-{epoch}"));
    fs::write(&dev, &*h.dev).map_err(|e| format!("{}: {e}", dev.display()))?;
    let note = if h.applied { " redo-skipped" } else { "" };
    append_line(log, &format!("{} activated {epoch}{note}", now_ns()))?;
    Ok((epoch, dev))
}

/// PoC-J: the re-emit, read and parsed ahead of `cont`.
struct Reemit {
    /// The newest committed batch: the one the promotion activates, since
    /// acks (and so commits) stopped before this was read.
    epoch: u64,
    frames: Vec<Vec<u8>>,
    /// Journaled frames from this stamp on are injected.
    bound: u64,
    up: journal::RawLink,
    tap: journal::RawLink,
}

/// Read the newest committed batch's held frames (from `held`, a memory
/// commit, else its record in `dir`) and the journal's replay bound, and
/// open the uplink and the guest's tap. Run once acks stopped.
fn prepare_reemit(
    dir: &Path,
    held: Option<&Held>,
    commits: &journal::Commits,
    inflight: u64,
) -> Result<Reemit> {
    let read;
    let (h, body): (delta::Header, &[u8]) = match held {
        Some(r) => (r.header.clone(), &r.payload),
        None => {
            let epoch = *committed(dir)?
                .last()
                .ok_or_else(|| format!("{}: no committed batch", dir.display()))?;
            let path = dir.join(delta::batch_name(epoch));
            read = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let nl = read
                .iter()
                .position(|&b| b == b'\n')
                .ok_or_else(|| format!("{}: no header line", path.display()))?;
            (
                delta::Header::parse(&String::from_utf8_lossy(&read[..=nl]))?,
                &read[nl + 1..],
            )
        }
    };
    let b = delta::layout(&h, body)?;
    let frames = delta::frames(b.frames)?
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();
    let bound = commits.replay_bound(h.parent, inflight);
    Ok(Reemit {
        epoch: h.epoch,
        frames,
        bound,
        up: journal::RawLink::open(crate::topology::Segment::Up.name(), false)?,
        tap: journal::RawLink::open(crate::qemu::TAP, false)?,
    })
}

/// PoC-J, once granted and promoted (the guest runs) with epoch `epoch`:
/// re-emit its held frames on the uplink, then inject the journaled client
/// frames since the ack of its parent into the guest's tap. Logs
/// `re-emitted <E> frames <n>` and `injected <n> since <t> overflowed <n>`.
fn after_promotion(r: Reemit, epoch: u64, log: &Path, ring: &Mutex<journal::Ring>) -> Result<()> {
    if r.epoch != epoch {
        return Err(format!(
            "re-emit prepared for batch {} but the promotion activated {epoch}",
            r.epoch
        ));
    }
    for f in &r.frames {
        r.up.send(f)?;
    }
    append(
        log,
        &format!("re-emitted {epoch} frames {}", r.frames.len()),
    )?;
    let (mut frames, overflowed) = {
        let g = ring.lock().map_err(|e| format!("journal: {e}"))?;
        (g.since(r.bound), g.overflowed)
    };
    for f in &mut frames {
        journal::fix_checksums(f);
        r.tap.send(f)?;
    }
    append(
        log,
        &format!(
            "injected {} since {} overflowed {overflowed}",
            frames.len(),
            r.bound
        ),
    )
    .map(drop)
}

/// Send each frame of a held-frames section out of the node's uplink, in
/// order; returns how many.
fn reemit_frames(section: &[u8]) -> Result<usize> {
    let frames = delta::frames(section)?;
    let up = journal::RawLink::open(crate::topology::Segment::Up.name(), false)?;
    for f in &frames {
        up.send(f)?;
    }
    Ok(frames.len())
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

/// Bytes the kernel holds unread on `s` (`FIONREAD`); 0 if it cannot say,
/// which only makes the `staged` figure an underestimate.
fn queued(s: &std::net::TcpStream) -> u64 {
    use std::os::fd::AsRawFd;
    const FIONREAD: u64 = 0x541b;
    let mut n: i32 = 0;
    // SAFETY: FIONREAD writes one int through the pointer.
    let rc = unsafe { ioctl(s.as_raw_fd(), FIONREAD, &mut n as *mut i32) };
    if rc == 0 {
        u64::try_from(n).unwrap_or(0)
    } else {
        0
    }
}

/// Append `<t> <line>` to the log through its own handle; returns `t`.
fn append(log: &Path, line: &str) -> Result<u64> {
    let t = now_ns();
    append_line(log, &format!("{t} {line}"))?;
    Ok(t)
}

/// The acks a receiver log records, as (epoch, stamp) in log order: the
/// `stored`, `committed` and planted `planted-ack-before-publication`
/// lines, each stamped just before its ack was sent, and the planted
/// `held ack-before-commit` point by its `acked-t`. The gate oracle's
/// `acks`. Pure.
pub fn acks_of_log(text: &str) -> Vec<(u64, u64)> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            let t = w.next()?.parse().ok()?;
            match w.next()? {
                "stored" | "committed" | "planted-ack-before-publication" => {
                    Some((w.next()?.parse().ok()?, t))
                }
                "held" => match w.collect::<Vec<_>>()[..] {
                    ["ack-before-commit", "epoch", e, "parent", _, "acked-t", a] => {
                        Some((e.parse().ok()?, a.parse().ok()?))
                    }
                    _ => None,
                },
                _ => None,
            }
        })
        .collect()
}

/// Crash-point hook: log `<t> <line>` and park until killed. A log that
/// cannot be written still parks: the rig then sees no `held` line and
/// reports the point not reached.
fn hold_at(log: &mut Sink, line: &str) -> ! {
    if let Err(e) = log_line!(log, "{} {line}", now_ns()).and_then(|()| log.flush()) {
        eprintln!("bennu-rig receive: receiver log: {e}");
    }
    crashpoint::park()
}

/// Set `armed` once stdin says `word` and append `<t> armed` to `log` (the
/// rig waits for that line). Anything else on stdin is reported and
/// ignored.
fn watch_stdin(armed: Arc<AtomicBool>, log: PathBuf, word: &'static str) {
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(|l| l.ok()) {
            if line.trim() != word {
                eprintln!("bennu-rig receive: ignoring stdin line '{line}'");
                continue;
            }
            armed.store(true, Ordering::SeqCst);
            let noted = append_line(&log, &format!("{} armed", now_ns()));
            if let Err(e) = noted {
                eprintln!("bennu-rig receive: {}: {e}", log.display());
            }
        }
    });
}

/// The non-shared RAM blocks (ROMs) of the seed batch, in the store: the
/// promoted standby loads them with `x-bennu-load-blocks`.
pub const BLOCKS: &str = "blocks";

/// Write the batch (header line and payload) as `batch-<epoch>`, whole.
fn commit(
    dir: &Path,
    h: &delta::Header,
    payload: &[u8],
    prefix: Crc32c,
    dev: &[u8],
) -> Result<PathBuf> {
    // Self-contained: the whole device state, so promotion needs no
    // older record. `prefix` is the CRC state over the pages and blocks.
    let pages = &payload[..payload.len() - dev_section_len(h)?];
    let mut crc = prefix;
    crc.update(dev);
    let record = delta::Header {
        blob: dev.len() as u64,
        crc: crc.finish(),
        dev: delta::Dev::Raw,
        ..h.clone()
    };
    write_whole(
        dir,
        &delta::batch_name(h.epoch),
        &[record.line().as_bytes(), pages, dev],
    )
}

fn dev_section_len(h: &delta::Header) -> Result<usize> {
    usize::try_from(h.blob).map_err(|e| e.to_string())
}

/// Write `parts` as `dir/name`, whole: staging file, fsync, rename, fsync
/// the directory.
fn write_whole(dir: &Path, name: &str, parts: &[&[u8]]) -> Result<PathBuf> {
    let staging = dir.join(format!("{name}.staging"));
    let committed = dir.join(name);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging)
        .map_err(|e| format!("{}: {e}", staging.display()))?;
    parts
        .iter()
        .try_for_each(|p| f.write_all(p))
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("{}: {e}", staging.display()))?;
    fs::rename(&staging, &committed).map_err(|e| format!("{}: {e}", committed.display()))?;
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| format!("{}: fsync: {e}", dir.display()))?;
    Ok(committed)
}

/// Every page of `batch` lies inside the RAM file (pages are ascending,
/// checked by `delta::decode`, so the last one decides).
fn fits(batch: &delta::Batch, ram: &File) -> Result<()> {
    let size = ram.metadata().map_err(|e| e.to_string())?.len();
    match batch.writes().map(|(off, _)| off).last() {
        Some(off) if off + delta::PAGE as u64 > size => Err(format!(
            "batch {}: page at {off:#x} is past the RAM file ({size:#x})",
            batch.header.epoch
        )),
        _ => Ok(()),
    }
}

/// Live seed: `pages` (ascending, from [`delta::decode_preship`]) into the
/// RAM file, each inside it.
fn write_seed(ram: &File, pages: &[(u64, &[u8])]) -> Result<()> {
    use std::os::unix::fs::FileExt;
    let size = ram.metadata().map_err(|e| e.to_string())?.len();
    for &(p, data) in pages {
        let off = p * delta::PAGE as u64;
        if off + delta::PAGE as u64 > size {
            return Err(format!("page at {off:#x} is past the RAM file ({size:#x})"));
        }
        ram.write_all_at(data, off)
            .map_err(|e| format!("write {off:#x}: {e}"))?;
    }
    Ok(())
}

fn apply_file(batch: &delta::Batch, ram: &File) -> Result<()> {
    apply_writes(batch, ram, batch.pages.len())
}

/// Write the first `n` pages of `batch` into the RAM file, a run of
/// adjacent pages in one write (their data is adjacent in the batch too).
fn apply_writes(batch: &delta::Batch, ram: &File, n: usize) -> Result<()> {
    use std::os::unix::fs::FileExt;
    fits(batch, ram)?;
    if batch.header.enc != delta::Encoding::Raw {
        return Err(format!(
            "batch {}: apply of encoded page data",
            batch.header.epoch
        ));
    }
    let pages = &batch.pages[..n];
    let mut i = 0;
    while i < pages.len() {
        let mut j = i + 1;
        while j < pages.len() && pages[j] == pages[j - 1] + 1 {
            j += 1;
        }
        let off = pages[i] * delta::PAGE as u64;
        ram.write_all_at(&batch.data[i * delta::PAGE..j * delta::PAGE], off)
            .map_err(|e| format!("batch {}: write {off:#x}: {e}", batch.header.epoch))?;
        i = j;
    }
    Ok(())
}

/// Committed batches in `dir`, ascending by epoch.
fn committed(dir: &Path) -> Result<Vec<u64>> {
    let mut v: Vec<u64> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| delta::epoch_of_batch_name(e.ok()?.file_name().to_str()?))
        .collect();
    v.sort_unstable();
    Ok(v)
}

fn drop_older(dir: &Path, epoch: u64) -> Result<()> {
    for e in committed(dir)?.into_iter().filter(|&e| e < epoch) {
        let p = dir.join(delta::batch_name(e));
        fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}

/// Promotion (the receiver is stopped): re-apply the newest committed
/// batch to the RAM file `ram` and write its device state to
/// `dev-<epoch>` in `dir`. Returns that epoch and file; an error if no
/// batch was ever committed.
pub fn redo_latest(dir: &Path, ram: &Path) -> Result<(u64, PathBuf)> {
    latest(dir, ram, true)
}

/// Promotion as [`redo_latest`], logging `<t> activated <E>` to the
/// receiver's `log`: the generation the standby goes live with. `redo`
/// false is the planted promote-without-redo: the newest committed batch
/// is activated without re-applying its pages (logged as
/// `activated <E> planted-without-redo`).
pub fn activate(dir: &Path, ram: &Path, log: &Path, redo: bool) -> Result<(u64, PathBuf)> {
    let (epoch, dev) = latest(dir, ram, redo)?;
    let plant = if redo { "" } else { " planted-without-redo" };
    append_line(log, &format!("{} activated {epoch}{plant}", now_ns()))?;
    Ok((epoch, dev))
}

fn latest(dir: &Path, ram: &Path, redo: bool) -> Result<(u64, PathBuf)> {
    let epoch = *committed(dir)?
        .last()
        .ok_or_else(|| format!("{}: no committed batch", dir.display()))?;
    let path = dir.join(delta::batch_name(epoch));
    let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let nl = bytes
        .iter()
        .position(|&b| b == b'\n')
        .ok_or_else(|| format!("{}: no header line", path.display()))?;
    let line = std::str::from_utf8(&bytes[..=nl]).map_err(|e| e.to_string())?;
    let h = delta::Header::parse(line)?;
    let batch = delta::decode(&h, &bytes[nl + 1..])?;
    let ram_file = OpenOptions::new()
        .write(true)
        .open(ram)
        .map_err(|e| format!("{}: {e}", ram.display()))?;
    if redo {
        apply_file(&batch, &ram_file)?;
    }
    let dev = dir.join(format!("dev-{epoch}"));
    fs::write(&dev, batch.blob).map_err(|e| format!("{}: {e}", dev.display()))?;
    Ok((epoch, dev))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A datagram on the heartbeat port that is not a heartbeat (a scan,
    /// a stray sender) is skipped; the heartbeat behind it is still heard.
    #[test]
    fn a_stray_datagram_does_not_end_the_heartbeat_watch() {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        tx.connect(sock.local_addr().unwrap()).unwrap();
        tx.send(b"\x00junk").unwrap();
        tx.send(b"hb 7 100 0 protected").unwrap();
        let mut buf = [0u8; 128];
        let h = drain_heartbeats(&sock, &mut buf).unwrap();
        assert_eq!(h.map(|h| h.seq), Some(7));
    }

    #[test]
    fn acks_are_read_from_every_ack_line() {
        let log = "bennu-receiver-log 1\nclock realtime\nmode delta\nlisten 1.2.3.4:5\nram /r\n\
                   10 committed 1 pages 3 blob 9 dev raw recv-t 8 received-t 9 committed-t 9\n\
                   11 applied 1\n\
                   20 planted-ack-before-publication 2\n\
                   25 held after-commit epoch 3 parent 2\n\
                   30 stored 4 bytes 7 recv-t 29\n31 closed 1.2.3.4:6\n\
                   40 held ack-before-commit epoch 5 parent 4 acked-t 39\n";
        assert_eq!(acks_of_log(log), [(1, 10), (2, 20), (4, 30), (5, 39)]);
    }

    fn scratch(name: &str) -> PathBuf {
        // Under target/, like the integration tests' CARGO_TARGET_TMPDIR.
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/unit-tmp/receiver-{name}-{}-{}",
            std::process::id(),
            now_ns()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_store_with_records_is_refused_naming_one() {
        let d = scratch("fresh-store");
        fs::write(d.join("guest.ram"), b"").unwrap();
        fresh_store(&d).unwrap();
        fs::write(d.join(delta::batch_name(7)), b"").unwrap();
        let e = fresh_store(&d).unwrap_err();
        assert!(e.contains("batch-7"), "{e}");
    }

    #[test]
    fn publishes_whole_checkpoints_under_current() {
        let d = scratch("whole");
        store(&d, 1, 3, &mut &b"abc"[..]).unwrap();
        assert_eq!(current(&d).unwrap(), (1, d.join("ckpt-1")));
        store(&d, 2, 2, &mut &b"xyz"[..]).unwrap();
        let (e, p) = current(&d).unwrap();
        assert_eq!((e, fs::read(p).unwrap()), (2, b"xy".to_vec()));
    }

    #[test]
    fn a_short_stream_is_never_published() {
        let d = scratch("short");
        store(&d, 1, 3, &mut &b"abc"[..]).unwrap();
        let e = store(&d, 2, 10, &mut &b"abc"[..]).unwrap_err();
        assert!(e.contains("3 of 10 bytes"), "{e}");
        assert_eq!(current(&d).unwrap(), (1, d.join("ckpt-1")));
        assert!(!d.join("ckpt-2").exists());
    }

    fn commit_raw(d: &Path, h: &delta::Header, payload: &[u8]) -> Result<PathBuf> {
        let (b, prefix) = delta::decode_keeping_prefix(h, payload)?;
        commit(d, h, payload, prefix, b.blob)
    }

    /// A batch whose device state came as a delta is rebuilt against the
    /// parent's state, checked by its CRC, and committed whole: redo needs
    /// no older record. Against another base the CRC refuses it.
    #[test]
    fn a_delta_device_state_is_rebuilt_checked_and_committed_whole() {
        use crate::delta::PAGE;
        let d = scratch("dev-delta");
        let ram = d.join("guest.ram");
        let (parent_dev, dev) = (b"devstate-one-xxxx".to_vec(), b"devstate-two-xxxx".to_vec());
        let enc = crate::devdelta::encode(&dev, &parent_dev).unwrap();
        let mut live = vec![0u8; 2 * PAGE];
        live[PAGE..].fill(7);
        let (h, payload) = delta::encode(2, 1, &[1], &live, &enc);
        let h = delta::Header {
            dev: delta::Dev::Xor,
            dev_crc: bennu_wire::crc32c::crc32c(&dev),
            ..h
        };
        let (b, prefix) = delta::decode_keeping_prefix(&h, &payload).unwrap();
        let whole = rebuild_dev(&h, b.blob, &parent_dev).unwrap();
        assert_eq!(whole, dev);
        commit(&d, &h, &payload, prefix, &whole).unwrap();
        fs::write(&ram, vec![0u8; 2 * PAGE]).unwrap();
        let (e, kept) = redo_latest(&d, &ram).unwrap();
        assert_eq!((e, fs::read(&kept).unwrap()), (2, dev.clone()));
        assert_eq!(fs::read(&ram).unwrap(), live);
        let e = rebuild_dev(&h, b.blob, b"devstate-0ne-xxxx").unwrap_err();
        assert!(
            e.contains("batch 2: device state (xor, against parent 1): crc32c"),
            "{e}"
        );
    }

    /// Invariant 3 for delta batches: a kill after commit, mid-apply, leaves
    /// the RAM file mixed; redo of the newest committed batch gives exactly
    /// its generation, and doing it twice changes nothing.
    #[test]
    fn redo_finishes_a_half_applied_batch() {
        use crate::delta::{self, PAGE};
        let d = scratch("redo");
        let ram = d.join("guest.ram");
        let mut live = vec![0u8; 8 * PAGE];
        let mut shadow = live.clone();
        live[PAGE..2 * PAGE].fill(1);
        live[5 * PAGE..6 * PAGE].fill(2);
        let pages = delta::sync_changed(&live, &mut shadow, 2);
        let (h, payload) = delta::encode(1, 0, &pages, &shadow, b"dev1");
        commit_raw(&d, &h, &payload).unwrap();
        // Killed after the first page was written.
        let mut half = vec![0u8; 8 * PAGE];
        half[PAGE..2 * PAGE].fill(1);
        fs::write(&ram, &half).unwrap();
        let (e, dev) = redo_latest(&d, &ram).unwrap();
        assert_eq!((e, fs::read(&dev).unwrap()), (1, b"dev1".to_vec()));
        assert_eq!(fs::read(&ram).unwrap(), live);
        redo_latest(&d, &ram).unwrap();
        assert_eq!(fs::read(&ram).unwrap(), live);
        // A staging file (killed mid-receive) is never redone.
        fs::write(d.join("batch-2.staging"), b"partial").unwrap();
        assert_eq!(redo_latest(&d, &ram).unwrap().0, 1);
        let empty = scratch("redo-empty");
        assert!(
            redo_latest(&empty, &ram)
                .unwrap_err()
                .contains("no committed batch")
        );
    }

    /// A kill between commit and drop_older leaves two committed batches:
    /// redo must take the newest, whose parent was fully applied.
    #[test]
    fn redo_takes_the_newest_of_two_committed_batches() {
        use crate::delta::{self, PAGE};
        let d = scratch("redo-two");
        let ram = d.join("guest.ram");
        let mut live = vec![0u8; 4 * PAGE];
        let mut shadow = live.clone();
        live[PAGE..2 * PAGE].fill(1);
        let p1 = delta::sync_changed(&live, &mut shadow, 1);
        let (h1, b1) = delta::encode(1, 0, &p1, &shadow, b"dev1");
        commit_raw(&d, &h1, &b1).unwrap();
        let gen1 = live.clone();
        live[PAGE..2 * PAGE].fill(2);
        live[3 * PAGE..].fill(3);
        let p2 = delta::sync_changed(&live, &mut shadow, 1);
        let (h2, b2) = delta::encode(2, 1, &p2, &shadow, b"dev2");
        commit_raw(&d, &h2, &b2).unwrap();
        fs::write(&ram, &gen1).unwrap();
        let (e, dev) = redo_latest(&d, &ram).unwrap();
        assert_eq!((e, fs::read(&dev).unwrap()), (2, b"dev2".to_vec()));
        assert_eq!(fs::read(&ram).unwrap(), live);
    }

    /// Activation logs the generation; the planted promote-without-redo
    /// leaves a half-applied batch torn, which redo would have finished.
    #[test]
    fn activate_logs_the_generation_and_without_redo_leaves_ram_torn() {
        use crate::delta::{self, PAGE};
        let d = scratch("activate");
        let (ram, log) = (d.join("guest.ram"), d.join("receiver.log"));
        fs::write(&log, "").unwrap();
        let mut live = vec![0u8; 4 * PAGE];
        let mut shadow = live.clone();
        live[..PAGE].fill(1);
        live[3 * PAGE..].fill(3);
        let pages = delta::sync_changed(&live, &mut shadow, 1);
        let (h, payload) = delta::encode(1, 0, &pages, &shadow, b"dev1");
        commit_raw(&d, &h, &payload).unwrap();
        let mut half = vec![0u8; 4 * PAGE];
        half[..PAGE].fill(1);
        fs::write(&ram, &half).unwrap();
        assert_eq!(activate(&d, &ram, &log, false).unwrap().0, 1);
        assert_eq!(fs::read(&ram).unwrap(), half);
        assert_eq!(activate(&d, &ram, &log, true).unwrap().0, 1);
        assert_eq!(fs::read(&ram).unwrap(), live);
        let logged: Vec<String> = fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|l| l.split_once(' ').unwrap().1.to_string())
            .collect();
        assert_eq!(logged, ["activated 1 planted-without-redo", "activated 1"]);
    }

    /// H-174fae63: once the detector stopped acks, no later batch of the
    /// old primary is committed or acked, also after the detector's own
    /// scope ended (it returns once promoted, before the process exits).
    #[test]
    fn no_batch_is_acked_after_the_detector_stopped_acks() {
        use crate::delta::PAGE;
        use std::net::TcpStream;
        let d = scratch("stop-acks");
        let ram_path = d.join("guest.ram");
        fs::write(&ram_path, vec![0u8; 2 * PAGE]).unwrap();
        let ram = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&ram_path)
            .unwrap();
        let mut log = Sink::create_new(&d.join("receiver.log")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let apply = Mutex::new(Acks::new(1));
        let (held, off) = (AtomicU64::new(0), AtomicBool::new(false));
        let live = vec![5u8; 2 * PAGE];
        let batch = |e: u64| {
            let (h, payload) = delta::encode(e, e - 1, &[e % 2], &live, b"dev");
            [h.line().into_bytes(), payload].concat()
        };
        let (acked, served) = std::thread::scope(|s| {
            let server = s.spawn(|| {
                serve(
                    &listener,
                    &d,
                    &ram,
                    &mut log,
                    (false, None, &off),
                    false,
                    &off,
                    &apply,
                    &held,
                    None,
                    None,
                    true,
                )
            });
            let mut up = TcpStream::connect(at).unwrap();
            let mut acks = BufReader::new(up.try_clone().unwrap());
            up.write_all(&batch(1)).unwrap();
            let mut first = String::new();
            acks.read_line(&mut first).unwrap();
            assert_eq!(first, delta::ack(1));
            // The detector: stops acks, promotes, returns.
            stop_acks(&apply).unwrap();
            up.write_all(&batch(2)).unwrap();
            up.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut next = String::new();
            let _ = acks.read_line(&mut next);
            drop((up, acks));
            (next, server.join().unwrap())
        });
        assert_eq!(acked, "", "acked after the detector stopped acks");
        let Err(StreamEnd::Ended(e)) = served else {
            panic!("{served:?}")
        };
        assert!(e.contains("batch 2") && e.contains("acks stopped"), "{e}");
        assert_eq!(held.load(Ordering::SeqCst), 1);
        // Memory commit: batch 1 is the record, applied, and no file.
        let mut rec = apply.lock().unwrap().held.clone().unwrap();
        assert_eq!((rec.header.epoch, rec.applied), (1, true));
        assert!(committed(&d).unwrap().is_empty());
        // Promotion redoes the pages only when the apply did not finish.
        let page1 = |p: &Path| fs::read(p).unwrap()[PAGE..2 * PAGE].to_vec();
        let promote_log = d.join("promote.log");
        File::create(&promote_log).unwrap();
        fs::write(&ram_path, vec![0u8; 4 * PAGE]).unwrap();
        activate_held(&rec, &d, &ram_path, &promote_log).unwrap();
        assert_eq!(
            page1(&ram_path),
            vec![0u8; PAGE],
            "an applied record is not redone"
        );
        rec.applied = false;
        let (e, dev) = activate_held(&rec, &d, &ram_path, &promote_log).unwrap();
        assert_eq!(page1(&ram_path), vec![5u8; PAGE]);
        assert_eq!((e, fs::read(dev).unwrap()), (1, b"dev".to_vec()));
        let logged = fs::read_to_string(&promote_log).unwrap();
        assert!(
            logged.contains("activated 1 redo-skipped\n") && logged.ends_with("activated 1\n"),
            "{logged}"
        );
    }

    /// TASK-0143: a receiver of term 2 refuses the old primary's stream
    /// (term 1, it lost the lease) and a newer primary's (term 3, it
    /// served on past this standby) before anything reaches the RAM file
    /// or the store, though a batch follows the hello; term 2 is served.
    #[test]
    fn a_standby_is_behind_a_later_term_held_by_another_node() {
        let l = |term, holder: &str| crate::witness::Lease {
            term,
            holder: holder.into(),
        };
        assert!(behind(&l(2, "primary"), 1, "standby"));
        assert!(!behind(&l(2, "standby"), 1, "standby"));
        assert!(!behind(&l(1, "primary"), 1, "standby"));
        assert!(!behind(&l(1, "primary"), 2, "standby"));
    }

    #[test]
    fn a_hello_of_another_term_is_refused_before_any_write() {
        use crate::delta::PAGE;
        use std::net::TcpStream;
        let live = vec![5u8; 2 * PAGE];
        let (h, payload) = delta::encode(1, 0, &[1], &live, b"dev");
        let batch = [h.line().into_bytes(), payload].concat();
        // One connection: hello `sent`, then the batch; the answers to
        // both, the serve result, the generation held, the RAM and store.
        let run = |name: &str, sent: u64| {
            let d = scratch(name);
            let ram_path = d.join("guest.ram");
            fs::write(&ram_path, vec![0u8; 2 * PAGE]).unwrap();
            let ram = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&ram_path)
                .unwrap();
            let mut log = Sink::create_new(&d.join("receiver.log")).unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let at = listener.local_addr().unwrap();
            let apply = Mutex::new(Acks::new(1));
            let (held, off) = (AtomicU64::new(0), AtomicBool::new(false));
            let (answers, served) = std::thread::scope(|s| {
                let server = s.spawn(|| {
                    let plants = (false, None, &off);
                    let (apply, held) = (&apply, &held);
                    serve(
                        &listener,
                        &d,
                        &ram,
                        &mut log,
                        plants,
                        false,
                        &off,
                        apply,
                        held,
                        None,
                        Some(2),
                        false,
                    )
                });
                let mut up = TcpStream::connect(at).unwrap();
                up.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut acks = BufReader::new(up.try_clone().unwrap());
                up.write_all(delta::hello(sent).as_bytes()).unwrap();
                let _ = up.write_all(&batch);
                let mut answers = String::new();
                while acks.read_line(&mut answers).is_ok_and(|n| n > 0)
                    && !answers.contains("committed")
                {}
                drop((up, acks));
                (answers, server.join().unwrap())
            });
            let ram_now = fs::read(&ram_path).unwrap();
            let stored = committed(&d).unwrap();
            (
                answers,
                served,
                held.load(Ordering::SeqCst),
                ram_now,
                stored,
            )
        };
        for (sent, want, behind) in [
            (1, "stale-term sender 1, receiver 2", false),
            (3, "stale-term standby 2, sender 3: resync needed", true),
        ] {
            let (answers, served, held, ram, stored) = run(&format!("hello-{sent}"), sent);
            assert_eq!(answers, format!("refused {want}\n"));
            let why = format!("{HELLO_REFUSED} {want}");
            let end = if behind {
                End::Resync(why)
            } else {
                End::Fatal(why)
            };
            assert_eq!(served.unwrap_err(), StreamEnd::Refused(end));
            assert!(delta::check_hello_reply(&answers, sent).is_err());
            assert_eq!((held, stored.len()), (0, 0), "hello {sent}: a batch got in");
            assert!(
                ram.iter().all(|&b| b == 0),
                "hello {sent}: RAM file written"
            );
        }
        let (answers, served, held, ram, stored) = run("hello-2", 2);
        assert_eq!(answers, format!("hello 2\n{}", delta::ack(1)));
        assert!(delta::check_hello_reply(answers.lines().next().unwrap(), 2).is_ok());
        assert!(served.is_ok(), "{served:?}");
        assert_eq!((held, stored), (1, vec![1]));
        assert_eq!(&ram[PAGE..], &live[PAGE..]);
    }
}
