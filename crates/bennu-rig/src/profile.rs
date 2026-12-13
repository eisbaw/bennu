//! `profile-<idle|txn|writer|kv>` (TASK-0087): what a guest workload does
//! to guest RAM, read from the outside. The guest boots on the primary with
//! its RAM in a shared file and the workload's knob; no supervisor, no
//! client (`txn` aside, which only names the reference guest). After
//! [`WARMUP`] the rig samples the RAM file every [`INTERVAL`] for
//! [`WINDOW`] against its own copy of the previous sample, and writes
//! `profile`: pages changed per interval (the dirty rate a cut every
//! [`INTERVAL`] would see), the hot set (distinct pages changed over the
//! window) and bytes changed per changed page (what a sub-page delta
//! encoding could save, TASK-0077).
//!
//! Limits: a page written with the bytes it held counts as unchanged here
//! (KVM's dirty log would report it), and the sampling is not atomic, so
//! a page written during a scan may count in the next interval.

use std::fmt::Write as _;
use std::fs::File;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use crate::delta::{self, PAGE};
use crate::mapping::Mapped;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::say;
use crate::topology::{GUEST_IP, GUEST_MAC, PRIMARY};

pub const INTERVAL: Duration = Duration::from_millis(100);
pub const WINDOW: Duration = Duration::from_secs(10);
/// Boot noise settles, the workloads' buffers are allocated and touched.
pub const WARMUP: Duration = Duration::from_secs(3);
const THREADS: usize = 8;

/// Bytes that differ between two pages. Pure.
pub fn bytes_changed(a: &[u8], b: &[u8]) -> u32 {
    a.iter().zip(b).filter(|(x, y)| x != y).count() as u32
}

/// One interval: the pages that changed and, per page, the bytes changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interval {
    pub pages: Vec<u64>,
    pub bytes: Vec<u32>,
}

/// Compare `live` with `shadow`, then bring `shadow` up to `live`.
pub fn step(live: &[u8], shadow: &mut [u8]) -> Interval {
    let pages = delta::changed(live, shadow, THREADS);
    let mut bytes = Vec::with_capacity(pages.len());
    for &p in &pages {
        let r = p as usize * PAGE..(p as usize + 1) * PAGE;
        bytes.push(bytes_changed(&live[r.clone()], &shadow[r.clone()]));
        shadow[r.clone()].copy_from_slice(&live[r]);
    }
    Interval { pages, bytes }
}

fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// The `profile` text of a run's intervals. Pure.
pub fn render(workload: &str, interval: Duration, samples: &[Interval]) -> String {
    let secs = interval.as_secs_f64();
    let mut per: Vec<f64> = samples.iter().map(|s| s.pages.len() as f64).collect();
    let mut hot: Vec<u64> = samples
        .iter()
        .flat_map(|s| s.pages.iter().copied())
        .collect();
    hot.sort_unstable();
    hot.dedup();
    let bytes: Vec<f64> = samples
        .iter()
        .flat_map(|s| s.bytes.iter().map(|&b| f64::from(b)))
        .collect();
    let changed_pages: f64 = per.iter().sum();
    let changed_bytes: f64 = bytes.iter().sum();
    let mean_bytes = if bytes.is_empty() {
        0.0
    } else {
        changed_bytes / bytes.len() as f64
    };
    let buckets = [(1, 8), (9, 64), (65, 512), (513, 2048), (2049, 4096)];
    let mut out = format!(
        "bennu-profile 1\nworkload {workload}\ninterval-ms {}\nintervals {}\n",
        interval.as_millis(),
        samples.len()
    );
    let _ = writeln!(
        out,
        "pages-changed-per-interval p50 {:.0} p90 {:.0} max {:.0}",
        quantile(&mut per.clone(), 0.5),
        quantile(&mut per.clone(), 0.9),
        quantile(&mut per, 1.0)
    );
    let _ = writeln!(
        out,
        "dirty-rate pages/s {:.0} MB/s {:.2}",
        changed_pages / (samples.len() as f64 * secs),
        changed_pages * PAGE as f64 / (samples.len() as f64 * secs) / 1e6
    );
    let _ = writeln!(
        out,
        "hot-set pages {} MiB {:.2}",
        hot.len(),
        hot.len() as f64 * PAGE as f64 / (1 << 20) as f64
    );
    let _ = writeln!(
        out,
        "bytes-changed-per-page mean {mean_bytes:.0} p50 {:.0} p90 {:.0}",
        quantile(&mut bytes.clone(), 0.5),
        quantile(&mut bytes.clone(), 0.9)
    );
    let _ = writeln!(
        out,
        "changed-bytes-share {:.3}",
        if changed_pages > 0.0 {
            changed_bytes / (changed_pages * PAGE as f64)
        } else {
            0.0
        }
    );
    for (lo, hi) in buckets {
        let n = bytes
            .iter()
            .filter(|&&b| b >= f64::from(lo) && b <= f64::from(hi))
            .count();
        let _ = writeln!(
            out,
            "pages-with-bytes-changed {lo}..{hi} {:.3}",
            n as f64 / bytes.len().max(1) as f64
        );
    }
    out
}

/// The workload and guest knobs of a `profile-<workload>` name. Pure.
pub fn parse(scenario: &str) -> Result<(&'static str, crate::qemu::Knobs)> {
    let d = crate::qemu::Knobs::default();
    Ok(match scenario.strip_prefix("profile-") {
        Some("idle") => ("idle", d),
        Some("writer") => (
            "writer",
            crate::qemu::Knobs {
                writer: Some(crate::poc::WRITER),
                ..d
            },
        ),
        Some("kv") => (
            "kv",
            crate::qemu::Knobs {
                kv: Some(crate::poc::KV),
                ..d
            },
        ),
        _ => return Err(format!("{scenario}: want profile-<idle|writer|kv>")),
    })
}

pub fn run(out: &Path, scenario: &str) -> Result<()> {
    let (workload, knobs) = parse(scenario)?;
    let mut rig = Rig::build(out)?;
    let ram_dir = rig.mount_tmpfs("primary-ram")?;
    let ram = ram_dir.join("guest.ram");
    rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&ram))?;
    thread::sleep(WARMUP);
    let f = File::open(&ram).map_err(|e| format!("{}: {e}", ram.display()))?;
    let live = Mapped::read_only(&f).map_err(|e| format!("map {}: {e}", ram.display()))?;
    let mut shadow = live.as_slice().to_vec();
    let mut samples = Vec::new();
    let start = Instant::now();
    let mut next = start + INTERVAL;
    while next <= start + WINDOW {
        thread::sleep(next.saturating_duration_since(Instant::now()));
        samples.push(step(live.as_slice(), &mut shadow));
        next += INTERVAL;
    }
    let text = render(workload, INTERVAL, &samples);
    write_new(&out.join("profile"), &text)?;
    say(&format!("{scenario}:\n{text}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_counts_bytes_and_catches_up() {
        let mut live = vec![0u8; 4 * PAGE];
        let mut shadow = live.clone();
        live[PAGE + 7] = 1;
        live[3 * PAGE..3 * PAGE + 100].fill(9);
        let s = step(&live, &mut shadow);
        assert_eq!(s.pages, vec![1, 3]);
        assert_eq!(s.bytes, vec![1, 100]);
        assert_eq!(shadow, live);
        assert_eq!(step(&live, &mut shadow).pages, Vec::<u64>::new());
    }

    #[test]
    fn render_reduces_intervals() {
        let s = [
            Interval {
                pages: vec![1, 2],
                bytes: vec![1, 4096],
            },
            Interval {
                pages: vec![2],
                bytes: vec![100],
            },
        ];
        let t = render("kv", Duration::from_millis(100), &s);
        assert!(t.contains("hot-set pages 2 "), "{t}");
        assert!(t.contains("dirty-rate pages/s 15 "), "{t}");
        assert!(t.contains("pages-with-bytes-changed 1..8 0.333"), "{t}");
        assert!(
            t.contains("pages-with-bytes-changed 2049..4096 0.333"),
            "{t}"
        );
    }
}
