//! Guest throughput on the host's clock (`bennu_bench`, crates/bennu-guest
//! `bench.rs`).
//!
//! The guest prints its work count as `bennu-guest: work <name> <count>
//! <ms>`, the ms on its own clock. That clock may stand still while QEMU
//! pauses the VM at a cut, so a rate on it hides the pauses. A
//! [`Stamper`] tails the console and writes each work line to `work.log`
//! as `<CLOCK_REALTIME ns> <name> <count>` when it arrives, and
//! [`host_rate`] takes the rate on those stamps.
//!
//! `bench-<cpu|mem<MiB>>[-m<MiB>]` ([`run`]) is the unprotected baseline:
//! the guest boots on the primary with its RAM in a shared file, as a
//! protected run's does, with no supervisor, gate or client; after
//! [`WARMUP`] the rate over [`WINDOW`] goes to `bench`. The protected side
//! is `measure-<bg|periodic|sense>-<cpu|mem<MiB>>[-m<MiB>]` (no client, the
//! policy's own cuts; `poc::parse_measure`) and
//! `eval-<candidate>-<cpu|mem<MiB>>...` (beside the transaction client;
//! `poc::parse_eval`).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bennu_harness::text::now_ns;

use crate::qemu::Bench;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::say;
use crate::topology::{GUEST_IP, GUEST_MAC, PRIMARY};

/// The stamped work lines of a run.
pub const WORK_LOG: &str = "work.log";
/// Boot noise settles and the buffer is touched once.
pub const WARMUP: Duration = Duration::from_secs(5);
pub const WINDOW: Duration = Duration::from_secs(30);
/// How often the stamper reads the console: the stamps' resolution.
const POLL: Duration = Duration::from_millis(10);

/// The workload word `cpu` or `mem<MiB>`. Pure.
pub fn parse_workload(w: &str) -> Option<Bench> {
    if w == "cpu" {
        return Some(Bench::Cpu);
    }
    let mib = w.strip_prefix("mem")?.parse().ok().filter(|m| *m > 0)?;
    Some(Bench::Mem { mib })
}

/// `(name, count)` of a console line `... bennu-guest: work <name> <count>
/// <ms>`; `None` for any other line. Pure.
pub fn work_line(l: &str) -> Option<(&str, u64)> {
    const KEY: &str = "bennu-guest: work ";
    let rest = &l[l.find(KEY)? + KEY.len()..];
    let mut f = rest.split_whitespace();
    let name = f.next()?;
    let count = f.next()?.parse().ok()?;
    f.next()?.parse::<u64>().ok()?;
    Some((name, count))
}

/// Work per second of `work.log` between host stamps `start` and `end`:
/// from the first sample at or after `start` to the last at or before
/// `end`. `None` with fewer than two samples there. Pure.
pub fn host_rate(work_log: &str, start: u64, end: u64) -> Option<f64> {
    let samples: Vec<(u64, u64)> = work_log
        .lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            let t = f.next()?.parse().ok()?;
            f.next()?;
            Some((t, f.next()?.parse().ok()?))
        })
        .filter(|&(t, _)| t >= start && t <= end)
        .collect();
    let (&(t0, c0), &(t1, c1)) = (samples.first()?, samples.last()?);
    (t1 > t0).then(|| (c1.saturating_sub(c0)) as f64 / ((t1 - t0) as f64 / 1e9))
}

/// Tails a console file in a thread, appending each work line to a log
/// with the host time it was read. Stops (and joins) on drop.
pub struct Stamper {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Stamper {
    pub fn start(console: PathBuf, log: PathBuf) -> Result<Stamper> {
        let mut out = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&log)
            .map_err(|e| format!("{}: {e}", log.display()))?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let (mut pos, mut partial) = (0u64, String::new());
            while !flag.load(Ordering::Relaxed) {
                if let Err(e) = tail(&console, &mut pos, &mut partial, &mut out) {
                    eprintln!("bennu-rig: work stamper: {e}");
                    return;
                }
                thread::sleep(POLL);
            }
        });
        Ok(Stamper {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Stamper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Read what `console` gained since `pos` and log its whole work lines.
/// A missing console (QEMU not started yet) is not an error.
fn tail(console: &Path, pos: &mut u64, partial: &mut String, out: &mut File) -> Result<()> {
    let mut f = match File::open(console) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", console.display())),
    };
    f.seek(SeekFrom::Start(*pos))
        .map_err(|e| format!("{}: {e}", console.display()))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)
        .map_err(|e| format!("{}: {e}", console.display()))?;
    if buf.is_empty() {
        return Ok(());
    }
    let t = now_ns();
    *pos += buf.len() as u64;
    partial.push_str(&String::from_utf8_lossy(&buf));
    let Some(end) = partial.rfind('\n') else {
        return Ok(());
    };
    let mut text = String::new();
    for l in partial[..end].lines() {
        if let Some((name, count)) = work_line(l) {
            text.push_str(&format!("{t} {name} {count}\n"));
        }
    }
    partial.drain(..=end);
    out.write_all(text.as_bytes())
        .map_err(|e| format!("{WORK_LOG}: {e}"))
}

/// The bench and machine of a `bench-<cpu|mem<MiB>>[-m<MiB>]` name. Pure.
pub fn parse(scenario: &str) -> Result<crate::qemu::Knobs> {
    let want = || format!("{scenario}: want bench-<cpu|mem<MiB>>[-m<MiB>]");
    let mut words = scenario.strip_prefix("bench-").ok_or_else(want)?.split('-');
    let bench = words.next().and_then(parse_workload).ok_or_else(want)?;
    let mut machine = crate::qemu::Machine::default();
    match words.next() {
        None => {}
        Some(m) => {
            machine.ram_mib = m
                .strip_prefix('m')
                .and_then(|n| n.parse().ok())
                .filter(|n| *n > 0)
                .ok_or_else(want)?;
        }
    }
    if words.next().is_some() {
        return Err(want());
    }
    Ok(crate::qemu::Knobs {
        bench: Some(bench),
        machine,
        ..crate::qemu::Knobs::default()
    })
}

pub fn run(out: &Path, scenario: &str) -> Result<()> {
    let knobs = parse(scenario)?;
    let mut rig = Rig::build(out)?;
    let ram_dir = rig.mount_tmpfs_sized("primary-ram", &knobs.machine.tmpfs_size())?;
    let ram = ram_dir.join("guest.ram");
    let console = out.join(format!("vm-{PRIMARY}")).join(crate::qemu::CONSOLE);
    let stamper = Stamper::start(console.clone(), out.join(WORK_LOG))?;
    rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&ram))?;
    thread::sleep(WARMUP);
    let start = now_ns();
    thread::sleep(WINDOW);
    let end = now_ns();
    drop(stamper);
    let log = fs::read_to_string(out.join(WORK_LOG)).map_err(|e| format!("{WORK_LOG}: {e}"))?;
    let host = host_rate(&log, start, end)
        .ok_or_else(|| format!("{scenario}: no work reports in the window ({WORK_LOG})"))?;
    let text = format!(
        "bennu-bench 1\nbench {}\nram-mib {}\nwindow-start-t {start}\nwindow-end-t {end}\n\
         work-per-s-host {host:.1}\n",
        scenario.strip_prefix("bench-").unwrap_or(scenario),
        knobs.machine.ram_mib,
    );
    write_new(&out.join("bench"), &text)?;
    say(&format!("{scenario}:\n{text}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workload_words() {
        assert_eq!(parse_workload("cpu"), Some(Bench::Cpu));
        assert_eq!(parse_workload("mem64"), Some(Bench::Mem { mib: 64 }));
        for bad in ["mem", "mem0", "memx", "cpu1", "txn"] {
            assert_eq!(parse_workload(bad), None, "{bad}");
        }
        let k = parse("bench-mem2048-m3072").unwrap();
        assert_eq!(k.bench, Some(Bench::Mem { mib: 2048 }));
        assert_eq!(k.machine.ram_mib, 3072);
        assert_eq!(
            parse("bench-cpu").unwrap().machine.ram_mib,
            crate::qemu::RAM_MIB
        );
        for bad in [
            "bench-",
            "bench-cpu-x",
            "bench-cpu-m0",
            "bench-cpu-m1-m2",
            "eval-cpu",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn work_lines_and_host_rate() {
        assert_eq!(
            work_line("\r[ 1.0] bennu-guest: work mem 120 250\r"),
            Some(("mem", 120))
        );
        assert_eq!(work_line("bennu-guest: work mem 120"), None);
        assert_eq!(work_line("bennu-guest: cpus 1"), None);
        let log =
            "1000000000 mem 0\n2000000000 mem 500\n3000000000 mem 1500\n4000000000 mem 9999\n";
        // The window keeps the 2nd and 3rd samples: 1000 MB in 1 s.
        assert_eq!(host_rate(log, 1_500_000_000, 3_500_000_000), Some(1000.0));
        assert_eq!(host_rate(log, 0, u64::MAX), Some(3333.0));
        assert_eq!(host_rate(log, 1_500_000_000, 2_500_000_000), None);
        assert_eq!(host_rate("", 0, u64::MAX), None);
    }

    #[test]
    fn stamper_logs_whole_work_lines_only() {
        let dir =
            std::env::temp_dir().join(format!("bennu-stamper-{}-{}", std::process::id(), now_ns()));
        fs::create_dir_all(&dir).unwrap();
        let (console, log) = (dir.join("console.log"), dir.join(WORK_LOG));
        let s = Stamper::start(console.clone(), log.clone()).unwrap();
        fs::write(
            &console,
            "boot\nbennu-guest: work cpu 7 250\nbennu-guest: work cpu 9",
        )
        .unwrap();
        thread::sleep(POLL * 20);
        drop(s);
        let text = fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1, "{text}");
        assert!(lines[0].ends_with(" cpu 7"), "{text}");
    }
}
