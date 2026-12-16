//! PoC measurements across runs: `bennu-rig poc-report DIR...` (PoC-A to
//! C journeys, one distribution per metric) and `bennu-rig policy-report
//! DIR...` (PoC-D cut policies, one row per policy and workload over the
//! runs' measurement windows, from each run's `measure` file).
//! Pure apart from reading the files; nothing here judges a run.
//!
//! Sources, per run: `supervisor.log` (per-epoch stamps, taken outside
//! the guest), `poc` (failover stamps and split), `gate.log` + `frames`
//! (packet hold: a guest frame's time at its tap to its time at the
//! switch, paired by the gate oracle's own rule).

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use bennu_harness::gate::{self as oracle, Frames, GateLog};

use crate::checkpoint::EpochRecord;
use crate::rig::Result;

/// Named samples, in insertion order.
#[derive(Debug, Default)]
pub struct Samples {
    series: Vec<(String, Vec<f64>)>,
}

impl Samples {
    pub fn push(&mut self, name: &str, v: f64) {
        match self.series.iter_mut().find(|(n, _)| n == name) {
            Some((_, s)) => s.push(v),
            None => self.series.push((name.to_string(), vec![v])),
        }
    }

    /// One row per metric: n, min, p50, p90, p99, max.
    pub fn table(&self) -> String {
        let mut out = format!(
            "{:<34} {:>6} {:>10} {:>10} {:>10} {:>10} {:>10}\n",
            "metric", "n", "min", "p50", "p90", "p99", "max"
        );
        for (name, v) in &self.series {
            let mut v = v.clone();
            v.sort_by(f64::total_cmp);
            let at = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
            let _ = writeln!(
                out,
                "{name:<34} {:>6} {:>10.3} {:>10.3} {:>10.3} {:>10.3} {:>10.3}",
                v.len(),
                at(0.0),
                at(0.5),
                at(0.9),
                at(0.99),
                at(1.0)
            );
        }
        out
    }
}

fn ms(a: u64, b: u64) -> f64 {
    b.saturating_sub(a) as f64 / 1e6
}

/// Per-epoch metrics of one `supervisor.log`. Planted early-release
/// epochs (never shipped) count for the pause only.
pub fn add_epochs(s: &mut Samples, log: &str) -> Result<()> {
    let mut prev_stop = None;
    for l in log.lines().filter(|l| l.starts_with("epoch ")) {
        let r = EpochRecord::parse(l)?;
        s.push(
            "pause-ms (stop sent..cont returned)",
            r.pause_ns() as f64 / 1e6,
        );
        s.push(
            "pause-min-ms (stopped..cont sent)",
            r.pause_min_ns() as f64 / 1e6,
        );
        s.push("  stop-cmd-ms", ms(r.stop_t, r.stopped_t));
        if let (Some(e), Some(p)) = (r.entry_t, r.paused_t) {
            // Fused cut: QEMU's stamps split the stop handoff.
            s.push(
                "    stop-sup-ms (stop mark..cut sent)",
                ms(r.stop_t, r.migrate_t),
            );
            s.push(
                "    stop-dispatch-ms (cut sent..QEMU entry)",
                ms(r.migrate_t, e),
            );
            s.push("    stop-vcpus-ms (entry..vCPUs paused)", ms(e, p));
            s.push("    stop-notify-ms (paused..stopped)", ms(p, r.stopped_t));
        }
        s.push("  block-ms (tc plug block)", ms(r.stopped_t, r.blocked_t));
        s.push(
            "  save-ms (migrate to postmigrate, or x-bennu-cut)",
            ms(r.migrate_t, r.cont_t),
        );
        if let (Some(sv), Some(sy), Some(cp)) = (r.save_us, r.sync_us, r.copy_us) {
            // PoC-C: QEMU's own split of x-bennu-cut.
            s.push("    cut-save-ms (device state)", sv as f64 / 1e3);
            if let Some(c) = r.cpusync_us {
                s.push("      cut-cpusync-ms (vCPU registers)", c as f64 / 1e3);
            }
            s.push("    cut-sync-ms (final dirty sync)", sy as f64 / 1e3);
            s.push("    cut-copy-ms (pages + state to file)", cp as f64 / 1e3);
            // The rest of stopped..cont: QMP and setup inside the cut.
            s.push(
                "    cut-other-ms (stopped..cont minus the three)",
                r.pause_min_ns() as f64 / 1e6 - (sv + sy + cp) as f64 / 1e3,
            );
        }
        if let (Some(a), Some(b)) = (r.compare_t, r.compared_t) {
            // PoC-A2: runs while QEMU saves, so it overlaps migrate-ms.
            s.push("  compare-ms (page diff, threads)", ms(a, b));
        }
        s.push("  cont-cmd-ms", ms(r.cont_t, r.resumed_t));
        if let (Some(n), Some(st)) = (r.notified_t, r.started_t) {
            s.push(
                "    cont-notify-ms (cont..resume notifiers done)",
                ms(r.cont_t, n),
            );
            s.push("    cont-vcpus-ms (notified..vCPUs told to run)", ms(n, st));
            s.push(
                "    cont-reply-ms (started..reply read)",
                ms(st, r.resumed_t),
            );
        }
        if let Some(p) = r.pages {
            s.push("pages-in-batch", p as f64);
        }
        if let Some(d) = r.dirty {
            s.push("pages-reported-dirty", d as f64);
        }
        if let (Some(c), Some(m)) = (r.changed, r.missed) {
            s.push("cross-check-changed", c as f64);
            s.push("cross-check-missed", m as f64);
        }
        s.push("qemu-total-ms (QEMU's own)", r.qemu_total_ms as f64);
        s.push("checkpoint-MB", r.bytes as f64 / 1e6);
        if let (Some(sh), Some(a)) = (r.shipped_t, r.acked_t) {
            s.push("ship-ms (send after cont)", ms(r.resumed_t, sh));
            s.push("store-ack-ms (sent..stored)", ms(sh, a));
            s.push("cut-to-release-ms", ms(r.stop_t, r.released_t));
        }
        s.push("skipped-ticks", r.skipped as f64);
        if let Some(p) = prev_stop {
            s.push("epoch-cycle-ms", ms(p, r.stop_t));
        }
        prev_stop = Some(r.stop_t);
    }
    Ok(())
}

/// Packet hold of one run: each guest frame that reached the switch,
/// from its tap to the switch.
pub fn add_hold(s: &mut Samples, gate_log: &str, frames: &str) -> Result<()> {
    let log = GateLog::parse(gate_log, "gate.log").map_err(|e| e.to_string())?;
    let frames = Frames::parse(frames, "frames").map_err(|e| e.to_string())?;
    let tl = oracle::timeline(&log)?;
    let (paired, _) = oracle::pair(&tl, &frames)?;
    for p in paired {
        if let Some(st) = p.switch_t {
            s.push("hold-ms (tap..switch)", ms(p.emit.t, st));
        }
    }
    Ok(())
}

/// The failover split of one `poc` artifact (`split-*` and
/// `failover-ms`; `none` values are skipped and counted).
pub fn add_failover(s: &mut Samples, poc: &str) {
    for l in poc.lines() {
        let Some((k, v)) = l.split_once(' ') else {
            continue;
        };
        if !(k.starts_with("split-") || k == "failover-ms") {
            continue;
        }
        match v.parse::<f64>() {
            Ok(x) => s.push(k, x),
            Err(_) => s.push(&format!("{k} none"), 1.0),
        }
    }
}

/// The report over `dirs`: per-run lines, then the distributions.
pub fn report(dirs: &[&Path]) -> Result<String> {
    let mut s = Samples::default();
    let mut runs = String::new();
    for d in dirs {
        let read = |f: &str| {
            fs::read_to_string(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))
        };
        let verdict = read("verdict")?;
        let kind = verdict
            .lines()
            .find_map(|l| l.strip_prefix("verdict "))
            .unwrap_or("none");
        let poc = read("poc")?;
        let field = |k: &str| {
            poc.lines()
                .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
                .unwrap_or("none")
                .to_string()
        };
        let _ = writeln!(
            runs,
            "{}: {kind}, promoted checkpoint {}, failover {} ms",
            d.display(),
            field("checkpoint-epoch"),
            field("failover-ms")
        );
        add_epochs(&mut s, &read("supervisor.log")?)?;
        add_hold(&mut s, &read("gate.log")?, &read("frames")?)?;
        add_failover(&mut s, &poc);
    }
    Ok(format!("{runs}\n{}", s.table()))
}

/// One cut-policy measurement run (`measure` + `supervisor.log` +
/// `gate.log` + `frames`), reduced to the PoC-D metrics over its window.
#[derive(Debug, Clone, PartialEq)]
pub struct PolicyRun {
    pub policy: String,
    pub workload: String,
    pub gate: String,
    pub window_s: f64,
    /// Checkpoints cut in the window (the seed excluded).
    pub ckpts: u64,
    /// Batches and PoC-F pre-ship messages of the window's epochs.
    pub bytes: u64,
    /// Of `bytes`, pre-shipped ahead of the cuts (PoC-F).
    pub pre_bytes: u64,
    pub acks: u64,
    pub pause_p50_ms: f64,
    /// Packet hold, tap to switch, of the frames emitted in the window
    /// (`None`: no frame).
    pub hold_p50_ms: Option<f64>,
    pub hold_max_ms: Option<f64>,
    /// The 99th percentile of the same holds (nearest rank).
    pub hold_p99_ms: Option<f64>,
    /// Frames emitted in the window that never reached the switch (still
    /// held when the run ended); not in the hold numbers.
    pub unreleased: u64,
    pub block_p50_ms: f64,
    /// The gate's release call with its drop check, p50.
    pub release_p50_ms: f64,
    /// Cut sent to release, p50 (the hold of a frame emitted just before the cut).
    pub cut_to_release_p50_ms: f64,
    /// p50 of QEMU's device save (`save-us`, PoC-C), of resumed to
    /// encoded (the supervisor reads and seals the batch), and of encoded
    /// to acked (send, the standby's checks and commit, the ack): ship+ack.
    pub save_p50_ms: Option<f64>,
    /// p50 of the rest of QEMU's split of a fused cut (PoC-C): the final
    /// dirty sync with the bitmap snapshot-and-clear (`sync-us`), and the
    /// scan of that snapshot over all pages plus the page write (`copy-us`).
    pub sync_p50_ms: Option<f64>,
    pub copy_p50_ms: Option<f64>,
    pub seal_p50_ms: Option<f64>,
    pub ship_ack_p50_ms: Option<f64>,
    /// Cuts per trigger word, e.g. `forced 3`.
    pub triggers: Vec<(String, u64)>,
    /// PoC-H: p50 of the supervisor's CPU time per cut (`cpu-us`) and of
    /// the page encode (`enc-us`); bytes that differ from the shadow per
    /// shipped page, over the window (`chg-bytes`, with a shadow only).
    pub cpu_p50_ms: Option<f64>,
    pub enc_p50_ms: Option<f64>,
    pub chg_per_page: Option<f64>,
    /// Pages shipped by the window's cuts, and the time the guest stood
    /// still in them (summed [`EpochRecord::pause_ns`], an upper bound).
    pub pages: u64,
    pub paused_ns: u64,
    /// A `bennu_bench` guest's work per second over the window on the
    /// host clock (`work.log`): unlike the guest's own clock, it counts the
    /// time the guest stood still.
    pub host_work_per_s: Option<f64>,
    /// The epochs cut in the window, ascending.
    pub epochs: Vec<u64>,
}

impl PolicyRun {
    pub fn bytes_per_s(&self) -> f64 {
        self.bytes as f64 / self.window_s
    }
    pub fn ckpts_per_s(&self) -> f64 {
        self.ckpts as f64 / self.window_s
    }
    pub fn bytes_per_ckpt(&self) -> Option<f64> {
        (self.ckpts > 0).then(|| self.bytes as f64 / self.ckpts as f64)
    }
    pub fn pages_per_ckpt(&self) -> Option<f64> {
        (self.ckpts > 0).then(|| self.pages as f64 / self.ckpts as f64)
    }
    /// Share of the window the guest stood still at cuts, percent.
    pub fn paused_pct(&self) -> f64 {
        self.paused_ns as f64 / 1e7 / self.window_s
    }
    pub fn txn_per_s(&self) -> f64 {
        self.acks as f64 / self.window_s
    }
    /// PoC-F: the share of the bytes pre-shipped, percent.
    pub fn pre_pct(&self) -> f64 {
        if self.bytes == 0 {
            0.0
        } else {
            100.0 * self.pre_bytes as f64 / self.bytes as f64
        }
    }
}

/// Nearest-rank 99th percentile.
fn p99(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    let i = (v.len() * 99).div_ceil(100).checked_sub(1)?;
    v.get(i).copied()
}

fn p50(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Reduce one run. Pure.
pub fn policy_run(
    measure: &str,
    sup_log: &str,
    gate_log: &str,
    frames: &str,
    work_log: Option<&str>,
) -> Result<PolicyRun> {
    let get = |k: &str| {
        measure
            .lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
            .ok_or_else(|| format!("measure: no '{k}'"))
    };
    let num =
        |k: &str| -> Result<u64> { get(k)?.parse().map_err(|e| format!("measure: {k}: {e}")) };
    let (start, end) = (num("window-start-t")?, num("window-end-t")?);
    if end <= start {
        return Err(format!("measure: empty window {start}..{end}"));
    }
    let records: Vec<EpochRecord> = sup_log
        .lines()
        .filter(|l| l.starts_with("epoch "))
        .map(EpochRecord::parse)
        .collect::<Result<_>>()?;
    let inside: Vec<&EpochRecord> = records
        .iter()
        .filter(|r| r.stop_t >= start && r.stop_t <= end && r.trigger.as_deref() != Some("seed"))
        .collect();
    let mut triggers: Vec<(String, u64)> = Vec::new();
    for r in &inside {
        let w = r.trigger.clone().unwrap_or_else(|| "none".into());
        match triggers.iter_mut().find(|(t, _)| *t == w) {
            Some((_, n)) => *n += 1,
            None => triggers.push((w, 1)),
        }
    }
    let log = GateLog::parse(gate_log, "gate.log").map_err(|e| e.to_string())?;
    let frames = Frames::parse(frames, "frames").map_err(|e| e.to_string())?;
    let (paired, _) = oracle::pair(&oracle::timeline(&log)?, &frames)?;
    let in_window: Vec<_> = paired
        .iter()
        .filter(|p| p.emit.t >= start && p.emit.t <= end)
        .collect();
    let holds: Vec<f64> = in_window
        .iter()
        .filter_map(|p| p.switch_t.map(|s| ms(p.emit.t, s)))
        .collect();
    // Emitted in the window but never at the switch (held when the run
    // ended): left out of the hold numbers, so counted here.
    let unreleased = (in_window.len() - holds.len()) as u64;
    let of =
        |f: &dyn Fn(&EpochRecord) -> f64| p50(inside.iter().map(|r| f(r)).collect()).unwrap_or(0.0);
    Ok(PolicyRun {
        policy: get("policy")?.to_string(),
        workload: get("workload")?.to_string(),
        gate: get("gate")?.to_string(),
        window_s: (end - start) as f64 / 1e9,
        ckpts: inside.len() as u64,
        bytes: inside
            .iter()
            .map(|r| r.bytes + r.pre_bytes.unwrap_or(0))
            .sum(),
        pre_bytes: inside.iter().filter_map(|r| r.pre_bytes).sum(),
        acks: num("acks")?,
        pause_p50_ms: of(&|r| r.pause_ns() as f64 / 1e6),
        hold_p50_ms: p50(holds.clone()),
        hold_max_ms: holds.iter().copied().reduce(f64::max),
        hold_p99_ms: p99(holds.clone()),
        unreleased,
        block_p50_ms: of(&|r| ms(r.stopped_t, r.blocked_t)),
        release_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.release_us)
            .map(|u| u as f64 / 1e3)
            .collect())
        .unwrap_or(0.0),
        cut_to_release_p50_ms: of(&|r| ms(r.stop_t, r.released_t)),
        save_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.save_us)
            .map(|u| u as f64 / 1e3)
            .collect()),
        sync_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.sync_us)
            .map(|u| u as f64 / 1e3)
            .collect()),
        copy_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.copy_us)
            .map(|u| u as f64 / 1e3)
            .collect()),
        seal_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.encoded_t.map(|e| ms(r.resumed_t, e)))
            .collect()),
        ship_ack_p50_ms: p50(inside
            .iter()
            .filter_map(|r| Some(ms(r.encoded_t?, r.acked_t?)))
            .collect()),
        cpu_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.cpu_us)
            .map(|u| u as f64 / 1e3)
            .collect()),
        enc_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.enc_us)
            .map(|u| u as f64 / 1e3)
            .collect()),
        chg_per_page: {
            let with: Vec<_> = inside.iter().filter(|r| r.chg_bytes.is_some()).collect();
            let pages: u64 = with.iter().filter_map(|r| r.pages).sum();
            (pages > 0)
                .then(|| with.iter().filter_map(|r| r.chg_bytes).sum::<u64>() as f64 / pages as f64)
        },
        pages: inside.iter().filter_map(|r| r.pages).sum(),
        paused_ns: inside.iter().map(|r| r.pause_ns()).sum(),
        host_work_per_s: work_log.and_then(|w| crate::bench::host_rate(w, start, end)),
        epochs: inside.iter().map(|r| r.epoch).collect(),
        triggers,
    })
}

/// `min..max` of a value over the runs of a cell.
pub(crate) fn range(v: impl Iterator<Item = f64>) -> String {
    let v: Vec<f64> = v.collect();
    match (
        v.iter().copied().reduce(f64::min),
        v.iter().copied().reduce(f64::max),
    ) {
        (Some(a), Some(b)) if (b - a).abs() < 0.05 * b.abs().max(1e-9) => format!("{a:.3}"),
        (Some(a), Some(b)) => format!("{a:.3}..{b:.3}"),
        _ => "-".into(),
    }
}

/// The PoC-D table: one row per (policy, workload, gate) cell with the
/// range over its runs, then one line per run. Pure.
pub fn policy_table(runs: &[PolicyRun]) -> String {
    let mut cells: Vec<(&str, &str, &str)> = Vec::new();
    for r in runs {
        let k = (r.policy.as_str(), r.workload.as_str(), r.gate.as_str());
        if !cells.contains(&k) {
            cells.push(k);
        }
    }
    let mut out = String::from(
        "# Ranges are min..max over the runs of a cell (one value: within 5%).\n\
         # MB/s and KB/ckpt: batch bytes shipped (pages + device state + header).\n\
         # hold: guest frame tap -> switch; pause: stop sent -> cont returned.\n\
         policy | workload | gate | runs | MB/s | KB/ckpt | ckpt/s | hold p50 ms | hold max ms | pause p50 ms | txn/s | block p50 ms | release p50 ms | cut-to-release p50 ms | save p50 ms | seal p50 ms | ship+ack p50 ms | pages/ckpt | paused % | work/s host\n",
    );
    for (p, w, g) in cells {
        let rs: Vec<&PolicyRun> = runs
            .iter()
            .filter(|r| (r.policy.as_str(), r.workload.as_str(), r.gate.as_str()) == (p, w, g))
            .collect();
        let _ = writeln!(
            out,
            "{p} | {w} | {g} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}",
            rs.len(),
            range(rs.iter().map(|r| r.bytes_per_s() / 1e6)),
            range(
                rs.iter()
                    .filter_map(|r| r.bytes_per_ckpt())
                    .map(|b| b / 1e3)
            ),
            range(rs.iter().map(|r| r.ckpts_per_s())),
            range(rs.iter().filter_map(|r| r.hold_p50_ms)),
            range(rs.iter().filter_map(|r| r.hold_max_ms)),
            range(rs.iter().filter(|r| r.ckpts > 0).map(|r| r.pause_p50_ms)),
            range(rs.iter().map(|r| r.txn_per_s())),
            range(rs.iter().filter(|r| r.ckpts > 0).map(|r| r.block_p50_ms)),
            range(rs.iter().filter(|r| r.ckpts > 0).map(|r| r.release_p50_ms)),
            range(
                rs.iter()
                    .filter(|r| r.ckpts > 0)
                    .map(|r| r.cut_to_release_p50_ms)
            ),
            range(rs.iter().filter_map(|r| r.save_p50_ms)),
            range(rs.iter().filter_map(|r| r.seal_p50_ms)),
            range(rs.iter().filter_map(|r| r.ship_ack_p50_ms)),
            range(rs.iter().filter_map(|r| r.pages_per_ckpt())),
            range(rs.iter().map(|r| r.paused_pct())),
            range(rs.iter().filter_map(|r| r.host_work_per_s)),
        );
    }
    out
}

/// `bennu-rig policy-report DIR...`: per-run lines, then the table.
pub fn policy_report(dirs: &[&Path]) -> Result<String> {
    let mut runs = Vec::new();
    let mut lines = String::new();
    for d in dirs {
        let read = |f: &str| {
            fs::read_to_string(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))
        };
        let work_log = read_work_log(d)?;
        let r = policy_run(
            &read("measure")?,
            &read("supervisor.log")?,
            &read("gate.log")?,
            &read("frames")?,
            work_log.as_deref(),
        )?;
        let trig: Vec<String> = r.triggers.iter().map(|(t, n)| format!("{t} {n}")).collect();
        let _ = writeln!(
            lines,
            "{}: {} {} {}: {:.2} s, {} ckpts ({}), {:.3} MB/s, {:.1} txn/s, hold p50 {:?} p99 {:?} max {:?} ms ({} unreleased), pause p50 {}",
            d.display(),
            r.policy,
            r.workload,
            r.gate,
            r.window_s,
            r.ckpts,
            trig.join(", "),
            r.bytes_per_s() / 1e6,
            r.txn_per_s(),
            r.hold_p50_ms.map(|v| (v * 100.0).round() / 100.0),
            r.hold_p99_ms.map(|v| (v * 100.0).round() / 100.0),
            r.hold_max_ms.map(|v| (v * 100.0).round() / 100.0),
            r.unreleased,
            if r.ckpts > 0 {
                format!("{:.2} ms", r.pause_p50_ms)
            } else {
                "-".to_string()
            },
        );
        runs.push(r);
    }
    Ok(format!("{lines}\n{}", policy_table(&runs)))
}

/// One silence run (`poc::silence`) reduced: what was cut
/// while the guest was silent, and what the first reply after it paid.
#[derive(Debug, Clone, PartialEq)]
pub struct SilenceRun {
    pub policy: String,
    pub writer: String,
    /// `measure`'s `variant`: link, background interval, PoC-F's tau.
    pub variant: String,
    /// Configured silence.
    pub silence_ms: u64,
    /// Measured: the client's ack before the silence to its release.
    pub silent_s: f64,
    /// Cuts that started inside the silence, per trigger word.
    pub silent_cuts: Vec<(String, u64)>,
    /// Batches cut in the silence and pre-ship messages before them.
    pub silent_bytes: u64,
    /// Of `silent_bytes`, pre-shipped (PoC-F).
    pub silent_pre_bytes: u64,
    /// Pages QEMU reported dirty per background batch in the silence, p50.
    pub bg_pages_p50: Option<f64>,
    /// The first cut after the silence (the reply's): its trigger, the
    /// pages QEMU reported dirty, bytes, pause, cut to release, and the
    /// time since the cut before it.
    pub reply_trigger: String,
    pub reply_pages: u64,
    pub reply_bytes: u64,
    pub reply_pause_ms: f64,
    pub reply_cut_to_release_ms: f64,
    pub reply_gap_ms: f64,
    /// Tap to switch of the first guest frame emitted after the silence.
    pub first_hold_ms: Option<f64>,
    /// The client's send to ack of the first transaction after it.
    pub first_rtt_ms: f64,
    /// Before the silence: hold p50 of the frames, RTT p50 (first
    /// transaction left out: it carries the connection's start).
    pub steady_hold_p50_ms: Option<f64>,
    pub steady_rtt_p50_ms: Option<f64>,
}

impl SilenceRun {
    pub fn silent_mb_per_s(&self) -> f64 {
        self.silent_bytes as f64 / 1e6 / self.silent_s
    }
    /// The reply batch's dirty pages over the time since the cut before
    /// it: the dirty rate the guest actually had, in pages/s.
    pub fn measured_rate(&self) -> f64 {
        self.reply_pages as f64 / (self.reply_gap_ms / 1e3)
    }
}

/// `send` and `ack` stamps per sequence number of a client log.
fn client_rtts(client_log: &str) -> Vec<(u64, f64)> {
    let mut sends: Vec<(u64, u64)> = Vec::new();
    let mut out = Vec::new();
    for l in client_log.lines() {
        let mut f = l.split(' ');
        let (Some(t), Some(kind), Some(seq)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let (Ok(t), Ok(seq)) = (t.parse::<u64>(), seq.parse::<u64>()) else {
            continue;
        };
        match kind {
            "send" => sends.push((seq, t)),
            "ack" => {
                if let Some(&(_, s)) = sends.iter().find(|(q, _)| *q == seq) {
                    out.push((seq, ms(s, t)));
                }
            }
            _ => {}
        }
    }
    out
}

/// Reduce one silence run. Pure.
pub fn silence_run(
    measure: &str,
    sup_log: &str,
    gate_log: &str,
    frames: &str,
    client_log: &str,
) -> Result<SilenceRun> {
    let get = |k: &str| {
        measure
            .lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
            .ok_or_else(|| format!("measure: no '{k}' (not a silence run?)"))
    };
    let num =
        |k: &str| -> Result<u64> { get(k)?.parse().map_err(|e| format!("measure: {k}: {e}")) };
    let (w_start, q_start, q_end) = (
        num("window-start-t")?,
        num("silence-start-t")?,
        num("silence-end-t")?,
    );
    let after = num("silence-after-ack")?;
    if q_end <= q_start {
        return Err(format!("measure: empty silence {q_start}..{q_end}"));
    }
    let records: Vec<EpochRecord> = sup_log
        .lines()
        .filter(|l| l.starts_with("epoch "))
        .map(EpochRecord::parse)
        .collect::<Result<_>>()?;
    let silent: Vec<&EpochRecord> = records
        .iter()
        .filter(|r| r.stop_t > q_start && r.stop_t < q_end)
        .collect();
    let mut silent_cuts: Vec<(String, u64)> = Vec::new();
    for r in &silent {
        let w = r.trigger.clone().unwrap_or_else(|| "none".into());
        match silent_cuts.iter_mut().find(|(t, _)| *t == w) {
            Some((_, n)) => *n += 1,
            None => silent_cuts.push((w, 1)),
        }
    }
    let i = records
        .iter()
        .position(|r| r.stop_t >= q_end)
        .ok_or("supervisor.log: no cut after the silence")?;
    let (reply, prev) = (
        &records[i],
        i.checked_sub(1)
            .map(|j| &records[j])
            .ok_or("supervisor.log: no cut before the reply's")?,
    );
    let log = GateLog::parse(gate_log, "gate.log").map_err(|e| e.to_string())?;
    let frames = Frames::parse(frames, "frames").map_err(|e| e.to_string())?;
    let (paired, _) = oracle::pair(&oracle::timeline(&log)?, &frames)?;
    let first_hold_ms = paired
        .iter()
        .filter(|p| p.emit.t >= q_end)
        .min_by_key(|p| p.emit.t)
        .and_then(|p| p.switch_t.map(|s| ms(p.emit.t, s)));
    let steady_holds: Vec<f64> = paired
        .iter()
        .filter(|p| p.emit.t >= w_start && p.emit.t < q_start)
        .filter_map(|p| p.switch_t.map(|s| ms(p.emit.t, s)))
        .collect();
    let rtts = client_rtts(client_log);
    let first_rtt_ms = rtts
        .iter()
        .find(|(q, _)| *q == after + 1)
        .map(|(_, v)| *v)
        .ok_or_else(|| format!("client.log: no send and ack of {}", after + 1))?;
    Ok(SilenceRun {
        policy: get("policy")?.to_string(),
        writer: get("writer")?.to_string(),
        variant: get("variant").unwrap_or("-").to_string(),
        silence_ms: num("silence-ms")?,
        silent_s: (q_end - q_start) as f64 / 1e9,
        silent_cuts,
        silent_bytes: silent
            .iter()
            .map(|r| r.bytes + r.pre_bytes.unwrap_or(0))
            .sum(),
        silent_pre_bytes: silent.iter().filter_map(|r| r.pre_bytes).sum(),
        bg_pages_p50: p50(silent
            .iter()
            .filter(|r| r.trigger.as_deref() == Some("background"))
            .filter_map(|r| r.dirty)
            .map(|d| d as f64)
            .collect()),
        reply_trigger: reply.trigger.clone().unwrap_or_else(|| "none".into()),
        reply_pages: reply
            .dirty
            .ok_or("supervisor.log: the reply's cut has no dirty count (not x-bennu-cut?)")?,
        reply_bytes: reply.bytes,
        reply_pause_ms: reply.pause_ns() as f64 / 1e6,
        reply_cut_to_release_ms: ms(reply.stop_t, reply.released_t),
        reply_gap_ms: ms(prev.stop_t, reply.stop_t),
        first_hold_ms,
        first_rtt_ms,
        steady_hold_p50_ms: p50(steady_holds),
        steady_rtt_p50_ms: p50(rtts
            .iter()
            .filter(|(q, _)| *q >= 2 && *q <= after)
            .map(|(_, v)| *v)
            .collect()),
    })
}

/// The silence table: one row per (policy, writer, silence) cell with
/// the range over its runs. Pure.
pub fn silence_table(runs: &[SilenceRun]) -> String {
    let mut cells: Vec<(&str, &str, u64, &str)> = Vec::new();
    for r in runs {
        let k = (
            r.policy.as_str(),
            r.writer.as_str(),
            r.silence_ms,
            r.variant.as_str(),
        );
        if !cells.contains(&k) {
            cells.push(k);
        }
    }
    cells.sort();
    let mut out = String::from(
        "# Ranges are min..max over the runs of a cell (one value: within 5%).\n\
         # silent: cuts started inside the silence (per trigger) and their MB/s.\n\
         # reply batch: the first cut after the silence; rate = its dirty pages / time since the cut before.\n\
         # first hold: tap -> switch of the first guest frame after the silence; RTT: client send -> ack.\n\
         # variant: shaped link, background interval b<s>, PoC-F retention tau<ms>; pre %: of the silent bytes.\n\
         policy | writer | variant | T s | runs | silent cuts | silent MB/s | silent pre % | bg batch pages | reply trigger | reply pages | rate pages/s | reply MB | reply pause ms | reply cut-to-release ms | first hold ms | first RTT ms | steady hold p50 ms | steady RTT p50 ms\n",
    );
    for (p, w, t, v) in cells {
        let rs: Vec<&SilenceRun> = runs
            .iter()
            .filter(|r| {
                (
                    r.policy.as_str(),
                    r.writer.as_str(),
                    r.silence_ms,
                    r.variant.as_str(),
                ) == (p, w, t, v)
            })
            .collect();
        let mut cuts: Vec<String> = Vec::new();
        for r in &rs {
            let c: Vec<String> = r
                .silent_cuts
                .iter()
                .map(|(t, n)| format!("{t} {n}"))
                .collect();
            let c = if c.is_empty() {
                "0".into()
            } else {
                c.join("+")
            };
            if !cuts.contains(&c) {
                cuts.push(c);
            }
        }
        let mut trig: Vec<&str> = Vec::new();
        for r in &rs {
            if !trig.contains(&r.reply_trigger.as_str()) {
                trig.push(&r.reply_trigger);
            }
        }
        let _ = writeln!(
            out,
            "{p} | {w} | {v} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}",
            t as f64 / 1e3,
            rs.len(),
            cuts.join(", "),
            range(rs.iter().map(|r| r.silent_mb_per_s())),
            range(rs.iter().map(|r| {
                if r.silent_bytes == 0 {
                    0.0
                } else {
                    100.0 * r.silent_pre_bytes as f64 / r.silent_bytes as f64
                }
            })),
            range(rs.iter().filter_map(|r| r.bg_pages_p50)),
            trig.join(", "),
            range(rs.iter().map(|r| r.reply_pages as f64)),
            range(rs.iter().map(|r| r.measured_rate())),
            range(rs.iter().map(|r| r.reply_bytes as f64 / 1e6)),
            range(rs.iter().map(|r| r.reply_pause_ms)),
            range(rs.iter().map(|r| r.reply_cut_to_release_ms)),
            range(rs.iter().filter_map(|r| r.first_hold_ms)),
            range(rs.iter().map(|r| r.first_rtt_ms)),
            range(rs.iter().filter_map(|r| r.steady_hold_p50_ms)),
            range(rs.iter().filter_map(|r| r.steady_rtt_p50_ms)),
        );
    }
    out
}

/// A run's `work.log`; `None` when it has none (only a `bennu_bench` guest
/// stamps its work).
fn read_work_log(d: &Path) -> Result<Option<String>> {
    match fs::read_to_string(d.join(crate::bench::WORK_LOG)) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}/{}: {e}", d.display(), crate::bench::WORK_LOG)),
    }
}

/// `bennu-rig silence-report DIR...`: per-run lines, then the table.
pub fn silence_report(dirs: &[&Path]) -> Result<String> {
    let mut runs = Vec::new();
    let mut lines = String::new();
    for d in dirs {
        let read = |f: &str| {
            fs::read_to_string(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))
        };
        let r = silence_run(
            &read("measure")?,
            &read("supervisor.log")?,
            &read("gate.log")?,
            &read("frames")?,
            &read("client.log")?,
        )
        .map_err(|e| format!("{}: {e}", d.display()))?;
        let _ = writeln!(
            lines,
            "{}: {} {} {:.1} s: silent cuts {:?} {:.3} MB/s; reply {} {} pages ({:.0} pages/s) pause {:.1} ms; first hold {:?} ms, RTT {:.1} ms",
            d.display(),
            r.policy,
            r.writer,
            r.silent_s,
            r.silent_cuts,
            r.silent_mb_per_s(),
            r.reply_trigger,
            r.reply_pages,
            r.measured_rate(),
            r.reply_pause_ms,
            r.first_hold_ms.map(|v| (v * 10.0).round() / 10.0),
            r.first_rtt_ms,
        );
        runs.push(r);
    }
    Ok(format!("{lines}\n{}", silence_table(&runs)))
}

/// One eval run (`poc::eval`, TASK-0088): the policy-run reduction of its
/// window before the kill, the kill -> next reply of its failover, and
/// the guest's own work rate.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalRun {
    pub candidate: String,
    pub run: PolicyRun,
    /// The kill stamp to the client's first ack after it.
    pub kill_to_reply_ms: Option<f64>,
    /// The guest's writer work per second (puts or page writes), from its
    /// console; `None` without a writer.
    pub work_per_s: Option<f64>,
    /// PoC-H, the standby, p50 over the window's epochs: received to
    /// decoded (the page decode, before the commit and ack), and the ack to
    /// `applied` (the page copy into its RAM file, after the ack).
    pub decode_p50_ms: Option<f64>,
    pub apply_p50_ms: Option<f64>,
    /// The replication link (`measure` `link`; `veth` before it was
    /// recorded).
    pub link: String,
    /// The standby's staging memory, max over the window's epochs: the
    /// committed batch plus later batches already waiting on the link
    /// (`staged` of `receiver.log`), bytes.
    pub staged_max: Option<u64>,
    /// Cuts in the window closed while the epoch before was unreleased
    /// (PoC-G: only possible with K above 1).
    pub overlapped: u64,
}

/// Of `epochs`, those whose `block` came before the release of the epoch
/// before them (or with that one never released): cut while it was in
/// flight. Pure.
pub fn overlapped_cuts(gate_log: &str, epochs: &[u64]) -> Result<u64> {
    let log = GateLog::parse(gate_log, "gate.log").map_err(|e| e.to_string())?;
    let tl = oracle::timeline(&log)?;
    Ok(epochs
        .iter()
        .filter(|&&e| {
            let block = tl.epoch(e).and_then(|x| x.block);
            let prev = e
                .checked_sub(1)
                .filter(|&p| p > 0)
                .and_then(|p| tl.epoch(p));
            match (block, prev) {
                (Some(b), Some(p)) => p.release.is_none_or(|r| r > b),
                _ => false,
            }
        })
        .count() as u64)
}

/// `staged` of each `committed` line of `receiver.log`, by epoch. Pure.
pub fn staged_bytes(receiver_log: &str) -> Vec<(u64, u64)> {
    receiver_log
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split(' ').collect();
            if w.get(1) != Some(&"committed") {
                return None;
            }
            let e = w.get(2)?.parse().ok()?;
            let i = w.iter().position(|x| *x == "staged")?;
            Some((e, w.get(i + 1)?.parse().ok()?))
        })
        .collect()
}

/// Per epoch of `receiver.log`: received-t to decoded-t, and the ack
/// (the `committed` line's stamp) to the `applied` line, ms. Lines of
/// logs older than the decode stamp give no decode time. Pure.
pub fn standby_times(receiver_log: &str) -> Vec<(u64, Option<f64>, Option<f64>)> {
    let mut out: Vec<(u64, Option<f64>, Option<f64>)> = Vec::new();
    let mut acked: Vec<(u64, u64)> = Vec::new();
    for l in receiver_log.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        let (Some(t), Some(kind), Some(e)) = (
            w.first().and_then(|v| v.parse::<u64>().ok()),
            w.get(1),
            w.get(2).and_then(|v| v.parse::<u64>().ok()),
        ) else {
            continue;
        };
        let key = |k: &str| {
            w.iter()
                .position(|x| *x == k)
                .and_then(|i| w.get(i + 1)?.parse::<u64>().ok())
        };
        match *kind {
            "committed" => {
                acked.push((e, t));
                let decode = match (key("received-t"), key("decoded-t")) {
                    (Some(r), Some(d)) => Some(ms(r, d)),
                    _ => None,
                };
                out.push((e, decode, None));
            }
            "applied" => {
                let a = acked.iter().rev().find(|(x, _)| *x == e).map(|&(_, a)| a);
                if let (Some(a), Some(row)) = (a, out.iter_mut().rev().find(|r| r.0 == e)) {
                    row.2 = Some(ms(a, t));
                }
            }
            _ => {}
        }
    }
    out
}

/// Work per second of a console's `bennu-guest: work <name> <count> <ms>`
/// lines, first to last (the guest's own clock). Pure.
pub fn work_rate(console: &str) -> Option<f64> {
    let points: Vec<(f64, f64)> = console
        .lines()
        .filter_map(|l| {
            let rest = &l[l.find("bennu-guest: work ")? + "bennu-guest: work ".len()..];
            let mut f = rest.split_whitespace().skip(1);
            Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?))
        })
        .collect();
    let (&(c0, t0), &(c1, t1)) = (points.first()?, points.last()?);
    (t1 > t0).then(|| (c1 - c0) / ((t1 - t0) / 1e3))
}

/// Reduce one eval run. Pure.
#[allow(clippy::too_many_arguments)]
pub fn eval_run(
    measure: &str,
    sup_log: &str,
    gate_log: &str,
    frames: &str,
    poc: &str,
    console: &str,
    receiver_log: &str,
    work_log: Option<&str>,
) -> Result<EvalRun> {
    let candidate = measure
        .lines()
        .find_map(|l| l.strip_prefix("candidate "))
        .ok_or("measure: no 'candidate' (not an eval run?)")?
        .to_string();
    let stamp = |k: &str| {
        poc.lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
            .and_then(|v| v.parse::<u64>().ok())
    };
    let kill_to_reply_ms = match (stamp("kill-t"), stamp("client-next-ack-t")) {
        (Some(k), Some(a)) => Some(ms(k, a)),
        _ => None,
    };
    let run = policy_run(measure, sup_log, gate_log, frames, work_log)?;
    let standby: Vec<_> = standby_times(receiver_log)
        .into_iter()
        .filter(|s| run.epochs.binary_search(&s.0).is_ok())
        .collect();
    Ok(EvalRun {
        candidate,
        kill_to_reply_ms,
        work_per_s: work_rate(console),
        decode_p50_ms: p50(standby.iter().filter_map(|s| s.1).collect()),
        apply_p50_ms: p50(standby.iter().filter_map(|s| s.2).collect()),
        link: measure
            .lines()
            .find_map(|l| l.strip_prefix("link "))
            .unwrap_or("veth")
            .to_string(),
        staged_max: staged_bytes(receiver_log)
            .into_iter()
            .filter(|(e, _)| run.epochs.binary_search(e).is_ok())
            .map(|(_, b)| b)
            .max(),
        overlapped: overlapped_cuts(gate_log, &run.epochs)?,
        run,
    })
}

/// The comparison table, markdown: one row per (candidate, workload),
/// ranges over its runs. Pure.
pub fn eval_table(runs: &[EvalRun]) -> String {
    let key = |r: &EvalRun| (r.candidate.clone(), r.run.workload.clone(), r.link.clone());
    let mut cells: Vec<(String, String, String)> = Vec::new();
    for r in runs {
        if !cells.contains(&key(r)) {
            cells.push(key(r));
        }
    }
    let mut out = String::from(
        "| candidate | workload | link | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s \
         | guest work/s | work/s host | paused % | KB/cut | pages/cut | sup CPU ms/cut | encode ms | standby decode ms | standby apply ms \
         | changed B/page | standby staged KB max | cuts overlapped | pre-shipped % \
         | QEMU save ms | QEMU sync ms | QEMU scan+copy ms |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (c, w, l) in cells {
        let rs: Vec<&EvalRun> = runs
            .iter()
            .filter(|r| key(r) == (c.clone(), w.clone(), l.clone()))
            .collect();
        let _ = writeln!(
            out,
            "| {c} | {w} | {l} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            rs.len(),
            range(
                rs.iter()
                    .filter(|r| r.run.ckpts > 0)
                    .map(|r| r.run.pause_p50_ms)
            ),
            range(rs.iter().filter_map(|r| r.run.hold_p50_ms)),
            range(rs.iter().filter_map(|r| r.kill_to_reply_ms)),
            range(rs.iter().map(|r| r.run.bytes_per_s() / 1e6)),
            range(rs.iter().map(|r| r.run.txn_per_s())),
            range(rs.iter().filter_map(|r| r.work_per_s)),
            range(rs.iter().filter_map(|r| r.run.host_work_per_s)),
            range(rs.iter().map(|r| r.run.paused_pct())),
            range(
                rs.iter()
                    .filter_map(|r| r.run.bytes_per_ckpt())
                    .map(|b| b / 1e3)
            ),
            range(rs.iter().filter_map(|r| r.run.pages_per_ckpt())),
            range(rs.iter().filter_map(|r| r.run.cpu_p50_ms)),
            range(rs.iter().filter_map(|r| r.run.enc_p50_ms)),
            range(rs.iter().filter_map(|r| r.decode_p50_ms)),
            range(rs.iter().filter_map(|r| r.apply_p50_ms)),
            range(rs.iter().filter_map(|r| r.run.chg_per_page)),
            range(
                rs.iter()
                    .filter_map(|r| r.staged_max)
                    .map(|b| b as f64 / 1e3)
            ),
            rs.iter()
                .map(|r| format!("{}/{}", r.overlapped, r.run.ckpts))
                .collect::<Vec<_>>()
                .join(" "),
            range(rs.iter().map(|r| r.run.pre_pct())),
            range(rs.iter().filter_map(|r| r.run.save_p50_ms)),
            range(rs.iter().filter_map(|r| r.run.sync_p50_ms)),
            range(rs.iter().filter_map(|r| r.run.copy_p50_ms)),
        );
    }
    out
}

/// `bennu-rig eval-report DIR...`: per-run lines, then the table.
pub fn eval_report(dirs: &[&Path]) -> Result<String> {
    let mut runs = Vec::new();
    let mut lines = String::new();
    for d in dirs {
        let read = |f: &str| {
            fs::read_to_string(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))
        };
        let work_log = read_work_log(d)?;
        let r = eval_run(
            &read("measure")?,
            &read("supervisor.log")?,
            &read("gate.log")?,
            &read("frames")?,
            &read("poc")?,
            &read("vm-primary/console.log")?,
            &read("receiver.log")?,
            work_log.as_deref(),
        )?;
        let _ = writeln!(
            lines,
            "{}: {} {} ({}): {:.2} s, {} ckpts, pause p50 {:.2} ms, hold p50 {:?} ms, kill -> reply {:?} ms, \
             {:.3} MB/s, {:.1} txn/s, work {:?}/s",
            d.display(),
            r.candidate,
            r.run.workload,
            r.link,
            r.run.window_s,
            r.run.ckpts,
            r.run.pause_p50_ms,
            r.run.hold_p50_ms.map(|v| (v * 100.0).round() / 100.0),
            r.kill_to_reply_ms.map(|v| v.round()),
            r.run.bytes_per_s() / 1e6,
            r.run.txn_per_s(),
            r.work_per_s.map(f64::round),
        );
        runs.push(r);
    }
    Ok(format!("{lines}\n{}", eval_table(&runs)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standby_times_pair_the_ack_with_its_apply() {
        let log = "bennu-receiver-log 1\n\
                   2000000 committed 1 pages 3 blob 9 dev raw recv-t 100 received-t 1000000 \
                   committed-t 1900000 decoded-t 1500000 enc xlz4\n\
                   5000000 applied 1\n\
                   6000000 committed 2 pages 1 blob 9 dev raw recv-t 8 received-t 9 committed-t 9\n\
                   6500000 applied 2\n7000000 closed x\n";
        assert_eq!(
            standby_times(log),
            [(1, Some(0.5), Some(3.0)), (2, None, Some(0.5))]
        );
    }

    #[test]
    fn overlapped_cuts_are_blocks_before_the_previous_release() {
        let log = "bennu-gate-log 1\nclock realtime\nnode primary\nlimit 1\n1000 install\n\
                   1010 inflight 2\n2000 stop 1\n2100 block 1\n2200 cont 1\n3000 stop 2\n\
                   3100 block 2\n3200 cont 2\n3300 ack 1\n3400 release 1\n4000 stop 3\n\
                   4100 block 3\n4200 cont 3\n";
        // 2 was cut while 1 was in flight, 3 while 2 was (never released).
        assert_eq!(overlapped_cuts(log, &[2]).unwrap(), 1);
        assert_eq!(overlapped_cuts(log, &[1, 2, 3]).unwrap(), 2);
        let staged =
            "bennu-receiver-log 1\n5 committed 2 pages 1 enc raw staged 8192\n6 applied 2\n";
        assert_eq!(staged_bytes(staged), vec![(2, 8192)]);
    }

    #[test]
    fn work_rate_reads_the_console() {
        let c = "[    1.0] kernel noise\nbennu-guest: work kv 0 1000\r\nbennu-guest: work kv 4000 3000\n\
                 garbage bennu-guest: work kv x 1\n";
        assert_eq!(work_rate(c), Some(2000.0));
        assert_eq!(work_rate("bennu-guest: work kv 5 1000\n"), None);
        assert_eq!(work_rate(""), None);
    }

    /// The silence splits the run: cuts inside it count as silent, the
    /// first cut after it is the reply's (gap from the cut before it), the
    /// first frame after it gives the first hold, and the client's
    /// transaction after the hold ack gives the first RTT.
    #[test]
    fn silence_run_splits_at_the_silence() {
        let ms = 1_000_000u64;
        let rec = |e: u64, stop: u64, trigger: &str, dirty: u64| EpochRecord {
            epoch: e,
            stop_t: stop,
            stopped_t: stop + ms,
            blocked_t: stop + ms,
            cont_t: stop + 5 * ms,
            resumed_t: stop + 6 * ms,
            bytes: dirty * 4096,
            released_t: stop + 40 * ms,
            dirty: Some(dirty),
            trigger: Some(trigger.into()),
            ..EpochRecord::default()
        };
        let sup = format!(
            "bennu-supervisor-log 1\n{}{}{}{}{}",
            rec(1, 100 * ms, "seed", 10).line(),
            rec(2, 900 * ms, "output", 20).line(),
            rec(3, 2000 * ms, "background", 1600).line(),
            rec(4, 3000 * ms, "background", 1400).line(),
            rec(5, 3500 * ms, "output", 800).line()
        );
        let mut gate = String::from(
            "bennu-gate-log 1\nclock realtime\nnode primary\nlimit 4194304\n1 install\n",
        );
        for (e, t) in [(1, 100), (2, 900), (3, 2000), (4, 3000), (5, 3500)] {
            let t = t * ms;
            gate.push_str(&format!(
                "{} stop {e}\n{} block {e}\n{} cont {e}\n{} ack {e}\n{} release {e}\n",
                t,
                t + ms,
                t + 5 * ms,
                t + 39 * ms,
                t + 40 * ms
            ));
        }
        let frames = format!(
            "bennu-gate-frames 1\nclock realtime\n{} emit 00000000000000aa tcp\n{} switch 00000000000000aa tcp\n\
             {} emit 00000000000000bb tcp\n{} switch 00000000000000bb tcp\n",
            899 * ms,
            941 * ms,
            3499 * ms,
            3541 * ms
        );
        let measure = format!(
            "bennu-measure 1\npolicy output-bg\nworkload silence\ngate queue\nwindow-start-t {}\nwindow-end-t {}\n\
             acks 3\nsilence-start-t {}\nsilence-end-t {}\nsilence-ms 2500\nwriter walk\ntransactions 3\nsilence-after-ack 2\n",
            500 * ms,
            3600 * ms,
            950 * ms,
            3450 * ms
        );
        let client = format!(
            "bennu-client-log 2\n1 connect\n{} send 1 00000000\n{} ack 1 00000000\n{} send 2 00000000\n{} ack 2 00000000\n\
             {} send 3 00000000\n{} ack 3 00000000\n{} end done\n",
            600 * ms,
            700 * ms,
            880 * ms,
            945 * ms,
            3460 * ms,
            3545 * ms,
            3546 * ms
        );
        let r = silence_run(&measure, &sup, &gate, &frames, &client).unwrap();
        assert_eq!(r.silent_cuts, vec![("background".to_string(), 2)], "{r:?}");
        assert_eq!(r.silent_bytes, 3000 * 4096);
        assert_eq!(r.bg_pages_p50, Some(1600.0));
        assert_eq!(
            (r.reply_trigger.as_str(), r.reply_pages, r.reply_gap_ms),
            ("output", 800, 500.0)
        );
        assert!((r.measured_rate() - 1600.0).abs() < 1e-9);
        assert_eq!(r.reply_cut_to_release_ms, 40.0);
        assert_eq!(r.first_hold_ms, Some(42.0));
        assert_eq!(r.first_rtt_ms, 85.0);
        assert_eq!(r.steady_hold_p50_ms, Some(42.0));
        assert_eq!(r.steady_rtt_p50_ms, Some(65.0));
        assert!((r.silent_s - 2.5).abs() < 1e-9);
        let t = silence_table(&[r.clone(), r]);
        assert!(
            t.contains(
                "output-bg | walk | - | 2.5 | 2 | background 2 | 4.915 | 0.000 | 1600.000 | output | 800.000"
            ),
            "{t}"
        );
        let plain = measure.replace("silence-start-t", "x");
        assert!(silence_run(&plain, &sup, &gate, &frames, &client).is_err());
    }

    #[test]
    fn table_has_order_statistics() {
        let mut s = Samples::default();
        for v in [3.0, 1.0, 2.0] {
            s.push("x", v);
        }
        let t = s.table();
        let row = t.lines().nth(1).unwrap();
        let cols: Vec<&str> = row.split_whitespace().collect();
        assert_eq!(
            cols,
            ["x", "3", "1.000", "2.000", "3.000", "3.000", "3.000"]
        );
    }

    #[test]
    fn epochs_give_pause_and_cycle() {
        let r = |e: u64, stop: u64| EpochRecord {
            epoch: e,
            stop_t: stop,
            stopped_t: stop + 1_000_000,
            blocked_t: stop + 4_000_000,
            migrate_t: stop + 4_000_000,
            completed_t: stop + 44_000_000,
            cont_t: stop + 45_000_000,
            resumed_t: stop + 47_000_000,
            bytes: 22_000_000,
            shipped_t: Some(stop + 127_000_000),
            acked_t: Some(stop + 128_000_000),
            released_t: stop + 131_000_000,
            ..EpochRecord::default()
        };
        let log = format!(
            "bennu-supervisor-log 1\n{}{}",
            r(1, 0).line(),
            r(2, 150_000_000).line()
        );
        let mut s = Samples::default();
        add_epochs(&mut s, &log).unwrap();
        let t = s.table();
        let row = |name: &str| t.lines().find(|l| l.starts_with(name)).unwrap().to_string();
        assert!(row("pause-ms").contains("47.000"), "{t}");
        assert!(row("epoch-cycle-ms").contains("150.000"), "{t}");
        assert!(row("ship-ms").contains("80.000"), "{t}");
    }

    /// The window keeps cuts and frames inside it, never the seed (the
    /// seed cut and a frame of epoch 4 are placed to catch either filter
    /// going missing); hold is tap to switch of each frame.
    #[test]
    fn policy_run_counts_the_window_only() {
        let ms = 1_000_000u64;
        let rec = |e: u64, stop: u64, trigger: &str| EpochRecord {
            epoch: e,
            stop_t: stop,
            stopped_t: stop + ms,
            blocked_t: stop + 2 * ms,
            cont_t: stop + 5 * ms,
            resumed_t: stop + 6 * ms,
            bytes: 400_000,
            released_t: stop + 10 * ms,
            trigger: Some(trigger.into()),
            ..EpochRecord::default()
        };
        let sup = format!(
            "bennu-supervisor-log 1\n{}{}{}{}",
            rec(1, 600 * ms, "seed").line(),
            rec(2, 1000 * ms, "output").line(),
            rec(3, 1500 * ms, "output").line(),
            rec(4, 9000 * ms, "output").line()
        );
        let mut gate = String::from(
            "bennu-gate-log 1\nclock realtime\nnode primary\nlimit 4194304\n1 install\n",
        );
        for (e, t) in [(1, 600), (2, 1000), (3, 1500), (4, 9000)] {
            let t = t * ms;
            gate.push_str(&format!(
                "{} stop {e}\n{} block {e}\n{} cont {e}\n{} ack {e}\n{} release {e}\n",
                t,
                t + 2 * ms,
                t + 5 * ms,
                t + 9 * ms,
                t + 10 * ms
            ));
        }
        let frames = format!(
            "bennu-gate-frames 1\nclock realtime\n{} emit 00000000000000aa arp\n{} switch 00000000000000aa arp\n{} emit 00000000000000bb arp\n{} switch 00000000000000bb arp\n\
{} emit 00000000000000cc arp\n{} switch 00000000000000cc arp\n",
            990 * ms,
            1012 * ms,
            1490 * ms,
            1516 * ms,
            8980 * ms,
            9011 * ms
        );
        let measure = format!(
            "bennu-measure 1\npolicy output\nworkload txn\ngate netlink\nwindow-start-t {}\nwindow-end-t {}\nacks 20\n",
            500 * ms,
            2500 * ms
        );
        let r = policy_run(&measure, &sup, &gate, &frames, None).unwrap();
        assert_eq!((r.ckpts, r.bytes, r.acks), (2, 800_000, 20));
        assert_eq!(r.triggers, vec![("output".to_string(), 2)]);
        assert!((r.window_s - 2.0).abs() < 1e-9);
        assert!((r.bytes_per_s() - 400_000.0).abs() < 1e-6);
        assert!((r.txn_per_s() - 10.0).abs() < 1e-9);
        assert_eq!(r.hold_p50_ms, Some(26.0));
        assert_eq!(r.hold_max_ms, Some(26.0));
        assert_eq!(r.unreleased, 0);
        assert_eq!(r.pause_p50_ms, 6.0);
        let t = policy_table(&[r.clone(), r]);
        assert!(
            t.contains("output | txn | netlink | 2 | 0.400 | 400.000 | 1.000 | 26.000"),
            "{t}"
        );
        let bad = measure.replace("window-end-t", "window-x");
        assert!(policy_run(&bad, &sup, &gate, &frames, None).is_err());
    }

    #[test]
    fn failover_split_counts_missing_values() {
        let mut s = Samples::default();
        add_failover(
            &mut s,
            "bennu-poc 1\nsplit-load-ms 30.5\nfailover-ms none\nkill-t 1\n",
        );
        let t = s.table();
        assert!(t.contains("split-load-ms"), "{t}");
        assert!(t.contains("failover-ms none"), "{t}");
        assert!(!t.contains("kill-t"), "{t}");
    }
}
