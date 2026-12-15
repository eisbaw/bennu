//! The held-egress waterlevel (TASK-0148): what the primary's output
//! queue (`filter-bennu`) holds over time, and how long the oldest batch
//! has waited for its ack. The supervisor samples `x-bennu-queue` every
//! [`PERIOD`] on a monitor of its own ([`crate::qmp::QUEUE_SOCKET`]) and
//! appends one line per sample to `queue.log`:
//!
//! `<t> held-bytes B held-packets P filling-packets F dropped-packets D
//! epoch E released R unacked-ms U tcp-rto-us T tcp-backoff K
//! tcp-retransmits N tcp-last-ack-ms A tcp-total-retrans X`
//!
//! `unacked-ms`: since the oldest batch in flight was handed to the
//! socket, 0 with none in flight: ack progress, a plain stat a witness
//! could be told later. The `tcp-*` fields are the replication socket's
//! `TCP_INFO` ([`crate::tcpopt`]). The oldest held frame's age is not in QEMU's
//! reply; [`summary`] derives it from the gate evidence instead.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bennu_harness::text::now_ns;

use crate::gate_io::QueueState;
use crate::qmp::{self, Qmp};
use crate::rig::Result;

/// The sampling period.
pub const PERIOD: Duration = Duration::from_millis(20);

/// One sample's line. Pure.
pub fn render(t: u64, q: &QueueState, unacked_ms: u64, tcp: &crate::tcpopt::Info) -> String {
    format!(
        "{t} held-bytes {} held-packets {} filling-packets {} dropped-packets {} epoch {} \
         released {} unacked-ms {unacked_ms} tcp-rto-us {} tcp-backoff {} tcp-retransmits {} \
         tcp-last-ack-ms {} tcp-total-retrans {}\n",
        q.held_bytes,
        q.held_packets,
        q.filling_packets,
        q.dropped_packets,
        q.epoch,
        q.released,
        tcp.rto_us,
        tcp.backoff,
        tcp.retransmits,
        tcp.last_ack_recv_ms,
        tcp.total_retrans
    )
}

/// Since when the oldest batch in flight waits for its ack (ns, 0: none),
/// set by the supervisor's send path.
pub type Unacked = Arc<AtomicU64>;
/// The replication socket the sampler reads TCP_INFO of; -1: none (the
/// supervisor serves unprotected, TASK-0138).
pub type Link = Arc<std::sync::atomic::AtomicI32>;

/// Sample the queue of the QEMU in `vm_dir` every [`PERIOD`] into `log`,
/// with the `TCP_INFO` of `link` (the replication socket, kept open by
/// the caller), from a thread of its own, until QEMU goes (then it logs
/// why and ends).
pub fn start(vm_dir: &Path, log: &Path, unacked: Unacked, link: Link) -> Result<()> {
    let mut q = Qmp::connect(
        vm_dir,
        qmp::QUEUE_SOCKET,
        Path::new("/dev/null"),
        "QEMU queue",
    )?;
    let mut f = File::create_new(log).map_err(|e| format!("{}: {e}", log.display()))?;
    std::thread::spawn(move || {
        let r = (|| -> Result<()> {
            loop {
                let s = QueueState::parse(&q.execute(r#"{"execute": "x-bennu-queue"}"#)?)?;
                let t = now_ns();
                let since = unacked.load(Ordering::SeqCst);
                let ms = if since == 0 {
                    0
                } else {
                    t.saturating_sub(since) / 1_000_000
                };
                // No stream while unprotected (TASK-0138): no TCP numbers.
                let tcp = match link.load(Ordering::SeqCst) {
                    fd if fd < 0 => crate::tcpopt::Info::default(),
                    fd => crate::tcpopt::info(fd)?,
                };
                f.write_all(render(t, &s, ms, &tcp).as_bytes())
                    .map_err(|e| format!("queue.log: {e}"))?;
                std::thread::sleep(PERIOD);
            }
        })();
        if let Err(e) = r {
            eprintln!("bennu-rig supervise: queue sampler: {e}");
        }
    });
    Ok(())
}

/// What a run's waterlevel came to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Summary {
    pub samples: u64,
    pub max_held_bytes: u64,
    pub max_held_packets: u64,
    /// Dropped by the tail-drop bound over the run (the last sample's count).
    pub dropped_packets: u64,
    pub max_unacked_ms: u64,
}

/// The [`Summary`] of a `queue.log`, over samples in `[from, to]`. A
/// last line cut short by the kill is skipped. Pure.
pub fn summary(text: &str, from: u64, to: u64) -> Result<Summary> {
    let mut s = Summary::default();
    for l in text.split_inclusive('\n').filter(|l| l.ends_with('\n')) {
        let w: Vec<&str> = l.trim_end().split(' ').collect();
        let t: u64 = w[0]
            .parse()
            .map_err(|e| format!("queue.log: '{}': {e}", l.trim_end()))?;
        let get = |k: &str| -> Result<u64> {
            w.iter()
                .position(|x| *x == k)
                .and_then(|i| w.get(i + 1)?.parse().ok())
                .ok_or_else(|| format!("queue.log: no '{k}' in '{}'", l.trim_end()))
        };
        if t < from || t > to {
            continue;
        }
        s.samples += 1;
        s.max_held_bytes = s.max_held_bytes.max(get("held-bytes")?);
        s.max_held_packets = s.max_held_packets.max(get("held-packets")?);
        s.dropped_packets = get("dropped-packets")?;
        s.max_unacked_ms = s.max_unacked_ms.max(get("unacked-ms")?);
    }
    Ok(s)
}

/// One run's waterlevel for the weather report: [`Summary`] of the
/// samples after the first cut, the oldest held frame's longest age, the
/// longest ship -> ack, and the batch cut after it (the catch-up).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Water {
    pub queue: Summary,
    /// Emitter -> switch, or -> the end of the capture for a frame that
    /// never left: the oldest held frame's age at its peak, ms.
    pub max_frame_age_ms: f64,
    /// Frames still held at the end (never at the switch).
    pub never_left: u64,
    pub max_ship_ack_ms: f64,
    /// The batch after the longest ship -> ack, bytes (`None`: none cut).
    pub catchup_bytes: Option<u64>,
}

/// The [`Water`] of a run from its `queue.log`, `supervisor.log`,
/// `gate.log` and `frames`, after its first cut. Pure.
pub fn water(queue_log: &str, sup_log: &str, gate_log: &str, frames: &str) -> Result<Water> {
    use bennu_harness::gate::{self as oracle, Frames, GateLog};
    let recs: Vec<crate::checkpoint::EpochRecord> = sup_log
        .lines()
        .filter(|l| l.starts_with("epoch "))
        .map(crate::checkpoint::EpochRecord::parse)
        .collect::<Result<_>>()?;
    let from = recs.first().map_or(0, |r| r.stop_t);
    let log = GateLog::parse(gate_log, "gate.log").map_err(|e| e.to_string())?;
    let fr = Frames::parse(frames, "frames").map_err(|e| e.to_string())?;
    let end = fr
        .emit
        .iter()
        .chain(&fr.switch)
        .map(|f| f.t)
        .max()
        .unwrap_or(0);
    let (paired, _) = oracle::pair(&oracle::timeline(&log)?, &fr)?;
    let after: Vec<_> = paired.iter().filter(|p| p.emit.t >= from).collect();
    let age =
        |p: &&oracle::Paired| (p.switch_t.unwrap_or(end).saturating_sub(p.emit.t)) as f64 / 1e6;
    let ship_ack = |r: &crate::checkpoint::EpochRecord| match (r.shipped_t, r.acked_t) {
        (Some(s), Some(a)) => Some(a.saturating_sub(s)),
        _ => None,
    };
    let worst = recs
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, r)| Some((i, ship_ack(r)?)))
        .max_by_key(|(_, d)| *d);
    Ok(Water {
        queue: summary(queue_log, from, u64::MAX)?,
        max_frame_age_ms: after.iter().map(age).fold(0.0, f64::max),
        never_left: after.iter().filter(|p| p.switch_t.is_none()).count() as u64,
        max_ship_ack_ms: worst.map_or(0.0, |(_, d)| d as f64 / 1e6),
        catchup_bytes: worst.and_then(|(i, _)| recs.get(i + 1)).map(|r| r.bytes),
    })
}

/// One row per run: `(run, verdict, water)`. Pure.
pub fn table(rows: &[(String, String, Water)]) -> String {
    let mut out = String::from(
        "| run | verdict | samples | max held KB | max held frames | tail-dropped | max unacked ms \
         | oldest held frame max age ms | frames never left | longest ship->ack ms | catch-up batch KB |\n\
         |---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (run, verdict, w) in rows {
        out.push_str(&format!(
            "| {run} | {verdict} | {} | {:.1} | {} | {} | {} | {:.1} | {} | {:.1} | {} |\n",
            w.queue.samples,
            w.queue.max_held_bytes as f64 / 1e3,
            w.queue.max_held_packets,
            w.queue.dropped_packets,
            w.queue.max_unacked_ms,
            w.max_frame_age_ms,
            w.never_left,
            w.max_ship_ack_ms,
            w.catchup_bytes
                .map_or("-".into(), |b| format!("{:.1}", b as f64 / 1e3)),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_round_trips_into_the_summary() {
        let q = |b, p, d| QueueState {
            epoch: 9,
            released: 7,
            held_packets: p,
            filling_packets: 1,
            held_bytes: b,
            max_held_bytes: 4 << 20,
            dropped_packets: d,
        };
        let log = format!(
            "{}{}{}{}",
            render(10, &q(100, 2, 0), 0, &Default::default()),
            render(20, &q(9000, 7, 1), 340, &Default::default()),
            render(30, &q(50, 1, 3), 0, &Default::default()),
            "40 held-bytes 1"
        );
        let s = summary(&log, 0, u64::MAX).unwrap();
        assert_eq!(
            s,
            Summary {
                samples: 3,
                max_held_bytes: 9000,
                max_held_packets: 7,
                dropped_packets: 3,
                max_unacked_ms: 340
            }
        );
        assert_eq!(summary(&log, 15, 25).unwrap().samples, 1);
        assert!(summary("x held-bytes 1\n", 0, 1).is_err());
    }
}
