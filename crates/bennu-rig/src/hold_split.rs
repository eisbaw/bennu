//! Where a held frame's time goes (TASK-0146): `bennu-rig hold-split
//! DIR...` splits each guest frame's hold (tap -> switch) over the
//! stages of the cycle that released it, from stamps the runs already
//! write: the supervisor's epoch records, the standby's `committed`
//! lines and the gate's frame captures. Pure apart from reading files.
//!
//! A frame of epoch E emitted at t0 waits, in order: behind the cycle
//! of E-1 (t0 before that cycle's release returned: it is held across
//! two cuts), for its own trigger, then for E's cut, pause, seal, send,
//! the standby's receive and commit, the ack's way back, the release
//! decision and the release itself. Each stage counts only from t0 on,
//! so the stages of one frame add up to its hold.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use bennu_harness::gate::{self as oracle, Frames, GateLog};

use crate::checkpoint::EpochRecord;
use crate::rig::Result;

/// The stages, in cycle order; each ends at the stamp named.
pub const STAGES: [&str; 12] = [
    "behind previous cycle (..prev release returned)",
    "event (..trigger read)",
    "cut sent (..x-bennu-cut sent)",
    "pause (..cut reply read)",
    "seal (..batch encoded)",
    "send (..written to socket)",
    "to standby (..payload read)",
    "standby commit (..committed)",
    "ack back (..ack read)",
    "release decision (..release sent)",
    "release call (..release returned)",
    "out (..at switch)",
];

/// One frame's hold split over [`STAGES`], ms; `two_cycles`: it waited
/// behind the previous cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub hold_ms: f64,
    pub stages: [f64; 12],
    pub two_cycles: bool,
}

/// The standby's stamps of epoch E: payload read, committed.
fn standby_stamps(receiver_log: &str) -> std::collections::HashMap<u64, (u64, u64)> {
    let mut out = std::collections::HashMap::new();
    for l in receiver_log.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        if w.get(1) != Some(&"committed") {
            continue;
        }
        let key = |k: &str| {
            w.iter()
                .position(|x| *x == k)
                .and_then(|i| w.get(i + 1)?.parse::<u64>().ok())
        };
        if let (Some(e), Some(r), Some(c)) = (
            w.get(2).and_then(|v| v.parse().ok()),
            key("received-t"),
            key("committed-t"),
        ) {
            out.insert(e, (r, c));
        }
    }
    out
}

/// The split of every frame emitted inside `[start, end]` that reached
/// the switch and whose epoch (and the one before) has a full record.
/// Pure.
pub fn splits(
    window: (u64, u64),
    sup_log: &str,
    gate_log: &str,
    frames: &str,
    receiver_log: &str,
) -> Result<Vec<Split>> {
    let records: std::collections::HashMap<u64, EpochRecord> = sup_log
        .lines()
        .filter(|l| l.starts_with("epoch "))
        .map(|l| EpochRecord::parse(l).map(|r| (r.epoch, r)))
        .collect::<Result<_>>()?;
    let standby = standby_stamps(receiver_log);
    let log = GateLog::parse(gate_log, "gate.log").map_err(|e| e.to_string())?;
    let frames = Frames::parse(frames, "frames").map_err(|e| e.to_string())?;
    let (paired, _) = oracle::pair(&oracle::timeline(&log)?, &frames)?;
    let mut out = Vec::new();
    for p in paired {
        let (t0, Some(sw)) = (p.emit.t, p.switch_t) else {
            continue;
        };
        if t0 < window.0 || t0 > window.1 {
            continue;
        }
        let (Some(r), Some(prev)) = (records.get(&p.epoch), records.get(&(p.epoch - 1))) else {
            continue;
        };
        let (Some(&(recv, committed)), Some(enc), Some(shipped), Some(acked)) =
            (standby.get(&p.epoch), r.encoded_t, r.shipped_t, r.acked_t)
        else {
            continue;
        };
        let us = |v: Option<u64>| v.unwrap_or(0) * 1000;
        let prev_done = prev.released_t + us(prev.release_us);
        let trigger = r.trigger_t.unwrap_or(r.stop_t);
        let ends = [
            prev_done,
            trigger,
            r.migrate_t,
            r.resumed_t,
            enc,
            shipped,
            recv,
            committed,
            acked,
            r.released_t,
            r.released_t + us(r.release_us),
            sw,
        ];
        let mut stages = [0.0; 12];
        let mut from = t0;
        for (i, &end) in ends.iter().enumerate() {
            let end = end.max(from);
            stages[i] = (end - from) as f64 / 1e6;
            from = end;
        }
        out.push(Split {
            hold_ms: (sw - t0) as f64 / 1e6,
            stages,
            two_cycles: t0 < prev_done,
        });
    }
    Ok(out)
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(((v.len() as f64 - 1.0) * p).round() as usize)
        .copied()
        .unwrap_or(f64::NAN)
}

/// The table over all frames of `runs`: per stage p50, p99 and mean
/// (means add up to the mean hold), then the share held across two cuts.
pub fn table(all: &[Split]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "| stage | p50 ms | p99 ms | mean ms |\n|---|---|---|---|"
    );
    let row = |out: &mut String, name: &str, mut v: Vec<f64>| {
        let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
        let _ = writeln!(
            out,
            "| {name} | {:.3} | {:.3} | {mean:.3} |",
            pct(&mut v, 0.5),
            pct(&mut v, 0.99)
        );
    };
    row(&mut out, "hold", all.iter().map(|s| s.hold_ms).collect());
    for (i, name) in STAGES.iter().enumerate() {
        row(&mut out, name, all.iter().map(|s| s.stages[i]).collect());
    }
    let two: Vec<&Split> = all.iter().filter(|s| s.two_cycles).collect();
    let _ = writeln!(
        out,
        "\nframes {}; held across two cuts {} ({:.1} %), their hold p50 {:.3} ms, the others' {:.3} ms",
        all.len(),
        two.len(),
        100.0 * two.len() as f64 / all.len().max(1) as f64,
        pct(&mut two.iter().map(|s| s.hold_ms).collect::<Vec<_>>(), 0.5),
        pct(
            &mut all
                .iter()
                .filter(|s| !s.two_cycles)
                .map(|s| s.hold_ms)
                .collect::<Vec<_>>(),
            0.5
        ),
    );
    out
}

/// `hold-split DIR...`: per run one line, then the table over all runs.
pub fn report(dirs: &[&Path]) -> Result<String> {
    let mut all = Vec::new();
    let mut lines = String::new();
    for d in dirs {
        let read = |f: &str| {
            fs::read_to_string(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))
        };
        let measure = read("measure")?;
        let num = |k: &str| -> Result<u64> {
            measure
                .lines()
                .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
                .ok_or_else(|| format!("measure: no '{k}'"))?
                .parse()
                .map_err(|e| format!("measure: {k}: {e}"))
        };
        let s = splits(
            (num("window-start-t")?, num("window-end-t")?),
            &read("supervisor.log")?,
            &read("gate.log")?,
            &read("frames")?,
            &read("receiver.log")?,
        )?;
        let mut h: Vec<f64> = s.iter().map(|x| x.hold_ms).collect();
        let two = s.iter().filter(|x| x.two_cycles).count();
        let _ = writeln!(
            lines,
            "{}: frames {}, hold p50 {:.3} p99 {:.3} ms, two cycles {two}",
            d.display(),
            s.len(),
            pct(&mut h, 0.5),
            pct(&mut h, 0.99)
        );
        all.extend(s);
    }
    Ok(format!("{lines}\n{}", table(&all)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_is_nearest_rank_on_sorted_values() {
        let mut v = vec![3.0, 1.0, 2.0];
        assert_eq!(pct(&mut v, 0.5), 2.0);
        assert_eq!(pct(&mut v, 0.99), 3.0);
    }
}
