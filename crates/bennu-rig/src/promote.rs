//! Promotion of the resident standby (PRD decision 12): redo the newest
//! committed batch, load the ROM blocks the seed shipped, load the batch's
//! device state, save it back where a device-state compare follows, `cont`,
//! `announce-self`. One path, driven either by the rig (`poc.rs`, through
//! its own QMP connection) or by the receiver's detector (`receiver.rs`,
//! through the standby's spare QMP socket), behind [`Monitor`]. It comes
//! in two halves, [`prepare_resident`] (nothing leaves the host) and
//! [`cont`] (the guest runs and emits), so the detector can prepare while
//! it waits for the witness's grant.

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

/// A standby made ready for `cont`: the stamps of [`Promotion`] up to
/// `resaved`. Nothing it did is visible outside the host: the vCPUs are
/// stopped and the NIC silent until [`cont`].
#[derive(Debug, Clone)]
pub struct Loaded {
    pub epoch: u64,
    pub bytes: u64,
    pub start: u64,
    pub prepare: Vec<(&'static str, u64)>,
    pub incoming: u64,
    pub loaded: u64,
    pub loaded_file: PathBuf,
    pub resave: Option<PathBuf>,
    pub resaved: u64,
}

/// Promote the resident standby whose receiver no longer runs:
/// [`prepare_resident`], then [`cont`].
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
    let l = prepare_resident(
        m, store, None, ram, log, blocks, snapshot, false, resave, start,
    )?;
    cont(m, l, mark)
}

/// Make the resident standby ready for `cont`, once nothing commits to
/// `store` any more: redo the newest committed batch into the RAM file
/// `ram` (finishing an apply a kill interrupted; idempotent; skipped for a
/// `held` memory commit whose apply finished; the activated
/// generation goes to the receiver's `log`), with `blocks` load the
/// non-shared RAM blocks the seed shipped, then [`load`] its device state.
/// With `snapshot`, the RAM file right after the redo is copied there (a
/// test step with its own split). With `track` (TASK-0116), dirty
/// tracking starts right after the redo, before anything loads, so the
/// promoted QEMU's bitmap holds every page that changes from the
/// generation on: what a delta rejoin ships back. With `resave`, the loaded device state
/// is saved back to [`RESAVE`] in `store` for a device-state compare.
/// The device-state load works once per QEMU process, so a standby that
/// did this can promote only this generation.
#[allow(clippy::too_many_arguments)]
pub fn prepare_resident<M: Monitor>(
    m: &mut M,
    store: &Path,
    held: Option<&receiver::Held>,
    ram: &Path,
    log: &Path,
    blocks: bool,
    snapshot: Option<&Path>,
    track: bool,
    resave: bool,
    start: (&'static str, u64),
) -> Result<Loaded> {
    let (epoch, dev, bytes) = match held {
        Some(h) => {
            let (e, d) = receiver::activate_held(h, store, ram, log)?;
            (e, d, h.bytes())
        }
        None => {
            let (e, d) = receiver::activate(store, ram, log, true)?;
            (e, d, file_len(&store.join(crate::delta::batch_name(e)))?)
        }
    };
    let redone = now_ns();
    let mut prepare = vec![start, ("split-redo-ms", redone)];
    if let Some(s) = snapshot {
        // Before the device-state load, which writes the kvmclock page.
        std::fs::copy(ram, s).map_err(|e| format!("snapshot {}: {e}", s.display()))?;
        prepare.push(("split-ram-snapshot-ms", now_ns()));
    }
    if track {
        // A first seed pass clears every bit (the index it writes is not
        // needed); from here on the bitmap is what changed.
        m.execute(&format!(
            r#"{{"execute": "x-bennu-seed-pass", "arguments": {{"filename": "{}"}}}}"#,
            store.join("tracked-from-promotion").display()
        ))?;
        prepare.push(("split-track-ms", now_ns()));
    }
    if blocks {
        load_blocks(m, &store.join(receiver::BLOCKS))?;
        prepare.push(("split-blocks-ms", now_ns()));
    }
    // Where the device-state load's time goes (TASK-0173): QEMU's and this
    // thread's scheduler and fault counters around it. Diagnostic only: a
    // failed lookup or read costs the line, never the promotion.
    let pid = qemu_pid(m)
        .inspect_err(|e| eprintln!("bennu-rig promote: device-load-stat: {e}"))
        .ok();
    let before = pid.map(threads);
    let me_before = counters(Path::new("/proc/thread-self"));
    let done = std::sync::atomic::AtomicBool::new(false);
    let (l, blocked_in) = thread::scope(|s| {
        let done = &done;
        let sampler = pid.map(|p| s.spawn(move || sample_blocked(p, done)));
        let l = load(
            m,
            epoch,
            bytes,
            &dev,
            start.1,
            prepare,
            resave.then(|| store.join(RESAVE)).as_deref(),
        );
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        let b = sampler.and_then(|h| h.join().ok()).unwrap_or_default();
        (l, b)
    });
    let l = l?;
    if let (Some(pid), Some(before)) = (pid, before) {
        let mut line = render_load_stat(
            l.loaded.saturating_sub(l.incoming),
            pid,
            &before,
            &threads(pid),
            me_before.zip(counters(Path::new("/proc/thread-self"))),
        );
        line.push_str(" blocked-in");
        for (w, n) in &blocked_in {
            line.push_str(&format!(" {w}:{n}"));
        }
        if let Err(e) = receiver::append_line(log, &format!("{} {line}", now_ns())) {
            eprintln!("bennu-rig promote: device-load-stat: {e}");
        }
    }
    Ok(l)
}

/// Scheduler and page-fault counters of one thread: time on a CPU and
/// waiting for one (`schedstat`, ns), minor and major faults (`stat`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    pub cpu_ns: u64,
    pub wait_ns: u64,
    pub minflt: u64,
    pub majflt: u64,
}

/// [`Counters`] from a thread's `schedstat` and `stat` text. Pure.
pub fn parse_counters(schedstat: &str, stat: &str) -> Option<Counters> {
    let mut s = schedstat.split_whitespace();
    let cpu_ns = s.next()?.parse().ok()?;
    let wait_ns = s.next()?.parse().ok()?;
    // Fields after the command name's closing ')' start at field 3 (state).
    let f: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some(Counters {
        cpu_ns,
        wait_ns,
        minflt: f.get(7)?.parse().ok()?,
        majflt: f.get(9)?.parse().ok()?,
    })
}

fn counters(task: &Path) -> Option<Counters> {
    let read = |f: &str| std::fs::read_to_string(task.join(f)).ok();
    parse_counters(&read("schedstat")?, &read("stat")?)
}

/// [`Counters`] of every thread of process `pid`, by thread id.
fn threads(pid: u64) -> Vec<(u64, Counters)> {
    let dir = PathBuf::from(format!("/proc/{pid}/task"));
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| {
            let e = e.ok()?;
            let tid = e.file_name().to_str()?.parse().ok()?;
            Some((tid, counters(&e.path())?))
        })
        .collect()
}

/// While `done` is false, every [`BLOCKED_SAMPLE`]: the kernel function
/// QEMU's main thread sleeps in (`wchan`) when it is not runnable (state
/// S or D), counted per function, most frequent first.
fn sample_blocked(pid: u64, done: &std::sync::atomic::AtomicBool) -> Vec<(String, u32)> {
    let task = PathBuf::from(format!("/proc/{pid}/task/{pid}"));
    let mut seen: std::collections::BTreeMap<String, u32> = Default::default();
    while !done.load(std::sync::atomic::Ordering::SeqCst) {
        let state = std::fs::read_to_string(task.join("stat"))
            .ok()
            .and_then(|s| {
                s.rsplit_once(')')
                    .and_then(|(_, r)| r.split_whitespace().next().map(str::to_string))
            });
        if matches!(state.as_deref(), Some("S" | "D")) {
            let w =
                std::fs::read_to_string(task.join("wchan")).unwrap_or_else(|_| "unknown".into());
            *seen
                .entry(format!("{}{}", state.unwrap_or_default(), w.trim()))
                .or_default() += 1;
        }
        thread::sleep(BLOCKED_SAMPLE);
    }
    let mut v: Vec<_> = seen.into_iter().collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    v
}

/// The period of [`sample_blocked`].
const BLOCKED_SAMPLE: Duration = Duration::from_micros(500);

/// The QEMU process behind `m`: the thread group of its first vCPU.
fn qemu_pid(m: &mut impl Monitor) -> Result<u64> {
    let reply = m.execute(r#"{"execute": "query-cpus-fast"}"#)?;
    let tid = crate::supervisor::vcpu_threads(&reply)?[0];
    let status = format!("/proc/{tid}/status");
    std::fs::read_to_string(&status)
        .ok()
        .and_then(|t| crate::policy::parse_status_tgid(&t))
        .ok_or_else(|| format!("{status}: no Tgid"))
}

/// The `device-load-stat` line: the load's `elapsed` (ns) and, over it,
/// QEMU's main thread (`pid`) and its other threads summed (a thread new
/// since `before` counts from 0), on CPU and waiting for one, their
/// faults, and the polling thread's own counters (`me`). What is left of
/// the main thread's elapsed time after its CPU and wait is time it was
/// blocked (sleeping, I/O, a lock). Pure.
pub fn render_load_stat(
    elapsed: u64,
    pid: u64,
    before: &[(u64, Counters)],
    after: &[(u64, Counters)],
    me: Option<(Counters, Counters)>,
) -> String {
    let delta = |a: Counters, b: Counters| Counters {
        cpu_ns: a.cpu_ns.saturating_sub(b.cpu_ns),
        wait_ns: a.wait_ns.saturating_sub(b.wait_ns),
        minflt: a.minflt.saturating_sub(b.minflt),
        majflt: a.majflt.saturating_sub(b.majflt),
    };
    let (mut main, mut other, mut faults) = (Counters::default(), Counters::default(), (0, 0));
    for &(tid, a) in after {
        let b = before
            .iter()
            .find(|(t, _)| *t == tid)
            .map_or_else(Counters::default, |x| x.1);
        let d = delta(a, b);
        faults = (faults.0 + d.minflt, faults.1 + d.majflt);
        if tid == pid {
            main = d;
        } else {
            other.cpu_ns += d.cpu_ns;
            other.wait_ns += d.wait_ns;
        }
    }
    let us = |ns: u64| ns / 1000;
    let blocked = elapsed.saturating_sub(main.cpu_ns + main.wait_ns);
    let (me_cpu, me_wait) = me.map_or(("unknown".into(), "unknown".into()), |(b, a)| {
        let d = delta(a, b);
        (us(d.cpu_ns).to_string(), us(d.wait_ns).to_string())
    });
    format!(
        "device-load-stat elapsed-us {} qemu-main-cpu-us {} qemu-main-wait-us {} \
         qemu-main-blocked-us {} qemu-other-cpu-us {} qemu-other-wait-us {} minflt {} majflt {} \
         poller-cpu-us {me_cpu} poller-wait-us {me_wait}",
        us(elapsed),
        us(main.cpu_ns),
        us(main.wait_ns),
        us(blocked),
        us(other.cpu_ns),
        us(other.wait_ns),
        faults.0,
        faults.1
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

/// [`load`], then [`cont`].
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
    let l = load(m, epoch, bytes, file, start, prepare, resave)?;
    cont(m, l, mark)
}

/// Load `file` into the paused standby and, with `resave`, save its device
/// state there (TESTING.md full-state oracle: `migrate-incoming` works
/// once per process, so the state the standby loaded is read back here,
/// before the guest runs). The save is a test step with its own split
/// (`split-dev-resave-ms`, 0 without it); the shipping path, which
/// compares nothing, skips it.
pub fn load(
    m: &mut impl Monitor,
    epoch: u64,
    bytes: u64,
    file: &Path,
    start: u64,
    prepare: Vec<(&'static str, u64)>,
    resave: Option<&Path>,
) -> Result<Loaded> {
    let incoming = now_ns();
    let loaded = load_device_state(m, epoch, file)?;
    if let Some(r) = resave {
        device_save(m, r)?;
    }
    let resaved = if resave.is_some() { now_ns() } else { loaded };
    Ok(Loaded {
        epoch,
        bytes,
        start,
        prepare,
        incoming,
        loaded,
        loaded_file: file.to_path_buf(),
        resave: resave.map(Path::to_path_buf),
        resaved,
    })
}

/// Run the loaded standby: `cont`, `mark` the promotion, announce. From
/// here on the standby emits, so a caller holding authority only by a
/// grant calls this after it.
pub fn cont<M: Monitor>(
    m: &mut M,
    l: Loaded,
    mark: impl FnOnce(&mut M) -> Result<u64>,
) -> Result<Promotion> {
    let cont = now_ns();
    m.execute(r#"{"execute": "cont"}"#)?;
    let promoted = mark(m)?;
    m.execute(ANNOUNCE_SELF)?;
    let announced = now_ns();
    Ok(Promotion {
        epoch: l.epoch,
        bytes: l.bytes,
        start: l.start,
        prepare: l.prepare,
        incoming: l.incoming,
        loaded: l.loaded,
        loaded_file: l.loaded_file,
        resave: l.resave,
        resaved: l.resaved,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_stat_splits_the_main_thread_and_counts_new_threads_from_zero() {
        let stat = "42 (qemu-system-x86) S 1 2 3 4 5 6 700 8 9 10 11 12";
        let c = parse_counters("5000 3000 7\n", stat).unwrap();
        assert_eq!(
            c,
            Counters {
                cpu_ns: 5000,
                wait_ns: 3000,
                minflt: 700,
                majflt: 9
            }
        );
        assert!(parse_counters("5000\n", stat).is_none());
        let k = |cpu, wait, min, maj| Counters {
            cpu_ns: cpu,
            wait_ns: wait,
            minflt: min,
            majflt: maj,
        };
        let ms = 1_000_000;
        let before = [(10, k(0, 0, 100, 1)), (11, k(5 * ms, 0, 0, 0))];
        let after = [
            (10, k(2 * ms, 6 * ms, 150, 3)),
            (11, k(6 * ms, ms, 0, 0)),
            (12, k(ms, 0, 4, 0)),
        ];
        let me = Some((k(0, 0, 0, 0), k(ms, 2 * ms, 0, 0)));
        assert_eq!(
            render_load_stat(10 * ms, 10, &before, &after, me),
            "device-load-stat elapsed-us 10000 qemu-main-cpu-us 2000 qemu-main-wait-us 6000 \
             qemu-main-blocked-us 2000 qemu-other-cpu-us 2000 qemu-other-wait-us 1000 minflt 54 \
             majflt 2 poller-cpu-us 1000 poller-wait-us 2000"
        );
    }
}
