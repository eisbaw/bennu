//! PoC measurements across runs: `remus-rig poc-report DIR...` (PoC-A to
//! C journeys, one distribution per metric) and `remus-rig policy-report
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

use remus_harness::gate::{self as oracle, Frames, GateLog};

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
        s.push("  block-ms (tc plug block)", ms(r.stopped_t, r.blocked_t));
        s.push(
            "  save-ms (migrate to postmigrate, or x-remus-cut)",
            ms(r.migrate_t, r.cont_t),
        );
        if let (Some(sv), Some(sy), Some(cp)) = (r.save_us, r.sync_us, r.copy_us) {
            // PoC-C: QEMU's own split of x-remus-cut.
            s.push("    cut-save-ms (device state)", sv as f64 / 1e3);
            s.push("    cut-sync-ms (final dirty sync)", sy as f64 / 1e3);
            s.push("    cut-copy-ms (pages + state to file)", cp as f64 / 1e3);
        }
        if let (Some(a), Some(b)) = (r.compare_t, r.compared_t) {
            // PoC-A2: runs while QEMU saves, so it overlaps migrate-ms.
            s.push("  compare-ms (page diff, threads)", ms(a, b));
        }
        s.push("  cont-cmd-ms", ms(r.cont_t, r.resumed_t));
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
    pub bytes: u64,
    pub acks: u64,
    pub pause_p50_ms: f64,
    /// Packet hold, tap to switch, of the frames emitted in the window
    /// (`None`: no frame).
    pub hold_p50_ms: Option<f64>,
    pub hold_max_ms: Option<f64>,
    /// Frames emitted in the window that never reached the switch (still
    /// held when the run ended); not in the hold numbers.
    pub unreleased: u64,
    pub block_p50_ms: f64,
    /// The gate's release call with its drop check, p50.
    pub release_p50_ms: f64,
    /// Cut sent to release, p50 (the hold of a frame emitted just before the cut).
    pub cut_to_release_p50_ms: f64,
    /// Cuts per trigger word, e.g. `forced 3`.
    pub triggers: Vec<(String, u64)>,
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
    pub fn txn_per_s(&self) -> f64 {
        self.acks as f64 / self.window_s
    }
}

fn p50(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Reduce one run. Pure.
pub fn policy_run(measure: &str, sup_log: &str, gate_log: &str, frames: &str) -> Result<PolicyRun> {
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
        bytes: inside.iter().map(|r| r.bytes).sum(),
        acks: num("acks")?,
        pause_p50_ms: of(&|r| r.pause_ns() as f64 / 1e6),
        hold_p50_ms: p50(holds.clone()),
        hold_max_ms: holds.iter().copied().reduce(f64::max),
        unreleased,
        block_p50_ms: of(&|r| ms(r.stopped_t, r.blocked_t)),
        release_p50_ms: p50(inside
            .iter()
            .filter_map(|r| r.release_us)
            .map(|u| u as f64 / 1e3)
            .collect())
        .unwrap_or(0.0),
        cut_to_release_p50_ms: of(&|r| ms(r.stop_t, r.released_t)),
        triggers,
    })
}

/// `min..max` of a value over the runs of a cell.
fn range(v: impl Iterator<Item = f64>) -> String {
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
         policy | workload | gate | runs | MB/s | KB/ckpt | ckpt/s | hold p50 ms | hold max ms | pause p50 ms | txn/s | block p50 ms | release p50 ms | cut-to-release p50 ms\n",
    );
    for (p, w, g) in cells {
        let rs: Vec<&PolicyRun> = runs
            .iter()
            .filter(|r| (r.policy.as_str(), r.workload.as_str(), r.gate.as_str()) == (p, w, g))
            .collect();
        let _ = writeln!(
            out,
            "{p} | {w} | {g} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}",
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
        );
    }
    out
}

/// `remus-rig policy-report DIR...`: per-run lines, then the table.
pub fn policy_report(dirs: &[&Path]) -> Result<String> {
    let mut runs = Vec::new();
    let mut lines = String::new();
    for d in dirs {
        let read = |f: &str| {
            fs::read_to_string(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))
        };
        let r = policy_run(
            &read("measure")?,
            &read("supervisor.log")?,
            &read("gate.log")?,
            &read("frames")?,
        )?;
        let trig: Vec<String> = r.triggers.iter().map(|(t, n)| format!("{t} {n}")).collect();
        let _ = writeln!(
            lines,
            "{}: {} {} {}: {:.2} s, {} ckpts ({}), {:.3} MB/s, {:.1} txn/s, hold p50 {:?} max {:?} ms ({} unreleased), pause p50 {}",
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

#[cfg(test)]
mod tests {
    use super::*;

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
            "remus-supervisor-log 1\n{}{}",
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
            "remus-supervisor-log 1\n{}{}{}{}",
            rec(1, 600 * ms, "seed").line(),
            rec(2, 1000 * ms, "output").line(),
            rec(3, 1500 * ms, "output").line(),
            rec(4, 9000 * ms, "output").line()
        );
        let mut gate = String::from(
            "remus-gate-log 1\nclock realtime\nnode primary\nlimit 4194304\n1 install\n",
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
            "remus-gate-frames 1\nclock realtime\n{} emit 00000000000000aa arp\n{} switch 00000000000000aa arp\n{} emit 00000000000000bb arp\n{} switch 00000000000000bb arp\n\
{} emit 00000000000000cc arp\n{} switch 00000000000000cc arp\n",
            990 * ms,
            1012 * ms,
            1490 * ms,
            1516 * ms,
            8980 * ms,
            9011 * ms
        );
        let measure = format!(
            "remus-measure 1\npolicy output\nworkload txn\ngate netlink\nwindow-start-t {}\nwindow-end-t {}\nacks 20\n",
            500 * ms,
            2500 * ms
        );
        let r = policy_run(&measure, &sup, &gate, &frames).unwrap();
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
        assert!(policy_run(&bad, &sup, &gate, &frames).is_err());
    }

    #[test]
    fn failover_split_counts_missing_values() {
        let mut s = Samples::default();
        add_failover(
            &mut s,
            "remus-poc 1\nsplit-load-ms 30.5\nfailover-ms none\nkill-t 1\n",
        );
        let t = s.table();
        assert!(t.contains("split-load-ms"), "{t}");
        assert!(t.contains("failover-ms none"), "{t}");
        assert!(!t.contains("kill-t"), "{t}");
    }
}
