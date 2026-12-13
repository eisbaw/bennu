//! PoC-A and PoC-A2 measurements across runs (`remus-rig poc-report DIR...`): reads
//! each run directory's raw data and prints one distribution per metric.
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
