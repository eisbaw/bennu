//! A sequential ICMP pinger of the guest (TASK-0135): measures how long
//! the guest's output is held while a node is being protected (the seed).
//! One echo at a time, the next sent `interval` after the reply, so the
//! longest round trip is the longest the client side waited for any
//! guest frame. The guest's kernel answers, so the reply is guest output
//! like any other and goes through the gate.
//!
//! Log (`pings`): `bennu-pings 1`, then one `<sent-t> <seq> <rtt-us>` line
//! per echo (`lost` instead of the round trip past [`DEADLINE`]).

use std::fs::File;
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use bennu_harness::text::now_ns;

use crate::probe::Probe;
use crate::rig::Result;

const MAGIC: &str = "bennu-pings 1";

/// How long one echo may wait for its reply: longer than any seed hold
/// measured (about 11 s at 8 GiB with the first cut stopped).
pub const DEADLINE: Duration = Duration::from_secs(60);

/// Ping `to` until killed, one line per echo in `log`.
pub fn run(to: Ipv4Addr, interval: Duration, log: &Path) -> Result<()> {
    let probe = Probe::open(to)?;
    let mut f = File::create_new(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let mut put = |line: String| {
        f.write_all(line.as_bytes())
            .map_err(|e| format!("{}: {e}", log.display()))
    };
    put(format!("{MAGIC}\n"))?;
    let mut seq = 0u16;
    loop {
        seq = seq.wrapping_add(1);
        let sent = now_ns();
        let rtt = probe.echo(seq, DEADLINE)?;
        put(match rtt {
            Some(r) => format!("{sent} {seq} {}\n", r.as_micros()),
            None => format!("{sent} {seq} lost\n"),
        })?;
        std::thread::sleep(interval);
    }
}

/// What a `pings` log says: echoes, lost ones, and the longest round
/// trip, us.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Summary {
    pub echoes: u64,
    pub lost: u64,
    pub max_rtt_us: u64,
}

/// The [`Summary`] of a `pings` log. A last line cut short by the kill
/// is skipped. Pure.
pub fn summary(text: &str) -> Result<Summary> {
    let mut lines = text.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some(MAGIC) {
        return Err(format!("pings: want '{MAGIC}' first"));
    }
    let mut s = Summary::default();
    for l in lines.filter(|l| l.ends_with('\n')) {
        let w: Vec<&str> = l.trim_end().split(' ').collect();
        let [_, _, rtt] = w[..] else {
            return Err(format!("pings: bad line '{}'", l.trim_end()));
        };
        s.echoes += 1;
        match rtt {
            "lost" => s.lost += 1,
            r => {
                let us: u64 = r.parse().map_err(|e| format!("pings: '{r}': {e}"))?;
                s.max_rtt_us = s.max_rtt_us.max(us);
            }
        }
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_round_trip_and_lost_echoes_are_counted() {
        let log = "bennu-pings 1\n10 1 300\n20 2 lost\n30 3 1500\n40 4 2";
        assert_eq!(
            summary(log).unwrap(),
            Summary {
                echoes: 3,
                lost: 1,
                max_rtt_us: 1500
            }
        );
        assert!(summary("10 1 300\n").is_err());
        assert!(summary("bennu-pings 1\n10 1\n").is_err());
    }
}
