//! Promotion of the resident standby (PRD decision 12): redo the newest
//! committed batch, load the ROM blocks the seed shipped, load the batch's
//! device state, save it back where a device-state compare follows, `cont`,
//! `announce-self`. One path, driven either by the rig (`poc.rs`, through
//! its own QMP connection) or by the receiver's detector (`receiver.rs`,
//! through the standby's spare QMP socket), behind [`Monitor`].

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::text::now_ns;

use crate::qmp::{self, Qmp};
use crate::receiver;
use crate::rig::Result;

/// QEMU's default announce parameters (migration parameters announce-*),
/// sent explicitly with `announce-self` at promotion so the switch
/// relearns the guest's port.
pub const ANNOUNCE_SELF: &str = r#"{"execute": "announce-self", "arguments": {"initial": 50, "max": 550, "rounds": 5, "step": 100}}"#;
/// Bounds the standby's device-state load and the resave.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(1);

/// A QMP monitor of the QEMU being promoted.
pub trait Monitor {
    /// Run one command; its `{"return": ...}` line, an error otherwise.
    fn execute(&mut self, cmd: &str) -> Result<String>;
}

impl Monitor for Qmp {
    fn execute(&mut self, cmd: &str) -> Result<String> {
        Qmp::execute(self, cmd)
    }
}

/// Stamps of the promotion, CLOCK_REALTIME ns.
#[derive(Debug, Clone)]
pub struct Promotion {
    pub epoch: u64,
    pub bytes: u64,
    /// Promotion began: the rig stopped the receiver, or the detector
    /// timed out.
    pub start: u64,
    /// The standby made ready to load, as contiguous `(split key, end
    /// stamp)` steps from `start`: PoC-A spawns QEMU and waits for its
    /// QMP monitor; the resident standby redoes the newest batch.
    pub prepare: Vec<(&'static str, u64)>,
    /// `migrate-incoming` sent; the VM `paused` with the state loaded.
    pub incoming: u64,
    pub loaded: u64,
    /// The stream the standby loaded, and its own device state saved
    /// right after the load (before `cont`) where a device-state compare
    /// follows (`None` on the shipping path: no vmdesc, no compare).
    /// `resaved` is the stamp after that save, equal to `loaded` without one.
    pub loaded_file: PathBuf,
    pub resave: Option<PathBuf>,
    pub resaved: u64,
    /// `cont` sent; promotion marked (what `mark` returned); `announce-self`
    /// returned.
    pub cont: u64,
    pub promoted: u64,
    pub announced: u64,
}

/// Promote the resident standby whose receiver no longer runs: redo the
/// newest committed batch in `store` into the RAM file `ram` (finishing an
/// apply a kill interrupted; idempotent; the activated generation goes to
/// the receiver's `log`), with `blocks` load the non-shared RAM blocks the
/// seed shipped, then [`load_and_cont`]. With `snapshot`, the RAM file
/// right after the redo is copied there (a test step with its own split).
/// With `resave`, the loaded device state is saved back to [`RESAVE`] in
/// `store` for a device-state compare.
#[allow(clippy::too_many_arguments)]
pub fn resident<M: Monitor>(
    m: &mut M,
    store: &Path,
    ram: &Path,
    log: &Path,
    blocks: bool,
    snapshot: Option<&Path>,
    resave: bool,
    start: (&'static str, u64),
    mark: impl FnOnce(&mut M) -> Result<u64>,
) -> Result<Promotion> {
    let (epoch, dev) = receiver::activate(store, ram, log, true)?;
    let redone = now_ns();
    let bytes = file_len(&store.join(crate::delta::batch_name(epoch)))?;
    let mut prepare = vec![start, ("split-redo-ms", redone)];
    if let Some(s) = snapshot {
        // Before the device-state load, which writes the kvmclock page.
        std::fs::copy(ram, s).map_err(|e| format!("snapshot {}: {e}", s.display()))?;
        prepare.push(("split-ram-snapshot-ms", now_ns()));
    }
    if blocks {
        load_blocks(m, &store.join(receiver::BLOCKS))?;
        prepare.push(("split-blocks-ms", now_ns()));
    }
    load_and_cont(
        m,
        epoch,
        bytes,
        &dev,
        start.1,
        prepare,
        resave.then(|| store.join(RESAVE)).as_deref(),
        mark,
    )
}

/// The standby's own device state, saved after its load at promotion.
pub const RESAVE: &str = "resaved.dev";

/// PoC-C: copy the non-shared RAM blocks (ROMs) the seed shipped into the
/// paused standby (`x-bennu-load-blocks`, by block name). Without them a
/// promoted guest that reboots finds no BIOS.
pub fn load_blocks(m: &mut impl Monitor, file: &Path) -> Result<()> {
    m.execute(&format!(
        r#"{{"execute": "x-bennu-load-blocks", "arguments": {{"filename": "{}"}}}}"#,
        file.display()
    ))
    .map(drop)
}

/// `migrate-incoming` of the device state `file` (checkpoint `epoch`);
/// returns once it is loaded and paused.
pub fn load_device_state(m: &mut impl Monitor, epoch: u64, file: &Path) -> Result<u64> {
    m.execute(&format!(
        r#"{{"execute": "migrate-incoming", "arguments": {{"uri": "file:{}"}}}}"#,
        file.display()
    ))?;
    let deadline = Instant::now() + LOAD_TIMEOUT;
    loop {
        let s = m.execute(r#"{"execute": "query-status"}"#)?;
        match qmp::field(&s, "status")? {
            "paused" => return Ok(now_ns()),
            "inmigrate" if Instant::now() <= deadline => thread::sleep(POLL),
            _ => {
                let q = m.execute(r#"{"execute": "query-migrate"}"#)?;
                return Err(format!(
                    "checkpoint {epoch} ({}) not loaded: {s} {q}",
                    file.display()
                ));
            }
        }
    }
}

/// Stock save of the stopped VM to `file` (device state only where guest
/// RAM is a shared file and x-ignore-shared is set). Bandwidth unlimited
/// (the default throttles even a stopped save); returns once the
/// migration completed and the VM is `postmigrate`, so a `cont` that
/// follows is not overridden.
pub fn device_save(m: &mut impl Monitor, file: &Path) -> Result<()> {
    m.execute(&format!(
        r#"{{"execute": "migrate-set-parameters", "arguments": {{"max-bandwidth": {}}}}}"#,
        crate::supervisor::MAX_BANDWIDTH
    ))?;
    m.execute(&format!(
        r#"{{"execute": "migrate", "arguments": {{"uri": "file:{}"}}}}"#,
        file.display()
    ))?;
    let deadline = Instant::now() + LOAD_TIMEOUT;
    loop {
        let q = m.execute(r#"{"execute": "query-migrate"}"#)?;
        match qmp::field(&q, "status")? {
            "completed" => break,
            "failed" | "cancelled" => return Err(format!("device save: {q}")),
            _ if Instant::now() > deadline => return Err(format!("device save: {q}")),
            _ => thread::sleep(POLL),
        }
    }
    loop {
        let s = m.execute(r#"{"execute": "query-status"}"#)?;
        match qmp::field(&s, "status")? {
            "postmigrate" => return Ok(()),
            _ if Instant::now() > deadline => {
                return Err(format!("after the device save: {s}"));
            }
            _ => thread::sleep(POLL),
        }
    }
}

/// Load `file` into the paused standby, with `resave` save its device
/// state there (TESTING.md full-state oracle: `migrate-incoming` works
/// once per process, so the state the standby loaded is read back here,
/// before the guest runs), `cont`, `mark` the promotion, announce. The
/// save is a test step with its own split (`split-dev-resave-ms`, 0
/// without it); the shipping path, which compares nothing, skips it.
#[allow(clippy::too_many_arguments)]
pub fn load_and_cont<M: Monitor>(
    m: &mut M,
    epoch: u64,
    bytes: u64,
    file: &Path,
    start: u64,
    prepare: Vec<(&'static str, u64)>,
    resave: Option<&Path>,
    mark: impl FnOnce(&mut M) -> Result<u64>,
) -> Result<Promotion> {
    let incoming = now_ns();
    let loaded = load_device_state(m, epoch, file)?;
    if let Some(r) = resave {
        device_save(m, r)?;
    }
    let resaved = if resave.is_some() { now_ns() } else { loaded };
    let cont = now_ns();
    m.execute(r#"{"execute": "cont"}"#)?;
    let promoted = mark(m)?;
    m.execute(ANNOUNCE_SELF)?;
    let announced = now_ns();
    Ok(Promotion {
        epoch,
        bytes,
        start,
        prepare,
        incoming,
        loaded,
        loaded_file: file.to_path_buf(),
        resave: resave.map(Path::to_path_buf),
        resaved,
        cont,
        promoted,
        announced,
    })
}

fn file_len(p: &Path) -> Result<u64> {
    Ok(std::fs::metadata(p)
        .map_err(|e| format!("{}: {e}", p.display()))?
        .len())
}
