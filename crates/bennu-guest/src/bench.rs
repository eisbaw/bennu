//! `bennu_bench=cpu` or `bennu_bench=mem:MIB`: a throughput benchmark that
//! never sleeps, for the slowdown protection costs a busy guest.
//!
//! - `cpu`: an xorshift loop in registers; work is millions of iterations.
//!   It dirties almost no RAM, so its slowdown is the cut pauses alone.
//! - `mem:MIB`: overwrites every byte of an MIB-MiB buffer, pass after
//!   pass; work is MB (10^6 bytes) written. Every page of the buffer is
//!   dirty again after one pass, so each cut carries up to the whole
//!   working set.
//!
//! Work is reported every [`REPORT`] of guest time as `bennu-guest: work
//! <cpu|mem> <count> <ms>`. The guest clock may stand still while the VM
//! is paused at a cut, so a rate meant to include the pauses must be
//! taken on the host's clock (the rig stamps the lines as they arrive).

use std::time::{Duration, Instant};

/// How often the work count is printed, guest time.
pub const REPORT: Duration = Duration::from_millis(250);
/// Bytes written between two clock reads in `mem`.
const CHUNK: usize = 1 << 20;
/// Iterations between two clock reads in `cpu`.
const SPIN: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bench {
    Cpu,
    Mem { mib: usize },
}

/// Parse `cpu` or `mem:MIB` (MIB > 0). Pure.
pub fn parse(s: &str) -> Option<Bench> {
    match s.split_once(':') {
        None if s == "cpu" => Some(Bench::Cpu),
        Some(("mem", mib)) => {
            let mib: usize = mib.parse().ok().filter(|m| *m > 0)?;
            Some(Bench::Mem { mib })
        }
        _ => None,
    }
}

/// One step of xorshift64. Pure.
fn xorshift(mut x: u64) -> u64 {
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

/// Run `b` forever, reporting through `report(name, count, since_start)`.
pub fn run(b: Bench, report: impl Fn(&str, u64, Duration)) -> ! {
    let start = Instant::now();
    let mut next_report = REPORT;
    let mut due = |count: u64, name: &str| {
        let t = start.elapsed();
        if t >= next_report {
            report(name, count, t);
            next_report = t + REPORT;
        }
    };
    match b {
        Bench::Cpu => {
            let mut x = 0x9E37_79B9_7F4A_7C15u64;
            let mut iters = 0u64;
            loop {
                for _ in 0..SPIN {
                    x = xorshift(x);
                }
                x = std::hint::black_box(x);
                iters += SPIN;
                due(iters / 1_000_000, "cpu");
            }
        }
        Bench::Mem { mib } => {
            let mut buf = vec![0u8; mib << 20];
            let mut round = 0u8;
            let mut bytes = 0u64;
            loop {
                round = round.wrapping_add(1);
                for chunk in buf.chunks_mut(CHUNK) {
                    chunk.fill(round);
                    std::hint::black_box(&mut *chunk);
                    bytes += chunk.len() as u64;
                    due(bytes / 1_000_000, "mem");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bench() {
        assert_eq!(parse("cpu"), Some(Bench::Cpu));
        assert_eq!(parse("mem:64"), Some(Bench::Mem { mib: 64 }));
        for bad in ["", "cpu:1", "mem", "mem:", "mem:0", "mem:x", "disk:1"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn xorshift_moves() {
        assert_ne!(xorshift(1), 1);
        assert_ne!(xorshift(xorshift(1)), xorshift(1));
    }
}
