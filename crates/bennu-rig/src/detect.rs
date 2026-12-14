//! Failure detection on the replication link (PRD open
//! decision 3), pure core. The supervisor sends a heartbeat datagram every
//! period on its own UDP socket (`supervisor.rs`); the receiver's detector
//! (`receiver.rs`) promotes the standby once none arrived for the timeout
//! while it holds a generation. Heartbeats travel apart from the batches,
//! so a long batch never delays one.
//!
//! The receiver logs `<t> detected ...` and `<t> self-promoted ...`
//! ([`render_self_promoted`]): the standby's own report, kept for the
//! timing split only. The rig never takes it as evidence that the standby
//! promoted; that comes from the standby's RARP in the capture.

use crate::promote::Promotion;
use crate::rig::Result;

/// One heartbeat datagram. Pure.
pub fn render(seq: u64, sent_t: u64) -> String {
    format!("hb {seq} {sent_t}\n")
}

/// `(seq, sent_t)` of a heartbeat datagram. Pure.
pub fn parse(datagram: &[u8]) -> Result<(u64, u64)> {
    let text = std::str::from_utf8(datagram).map_err(|e| format!("heartbeat: {e}"))?;
    let mut w = text.trim_end().split(' ');
    match (w.next(), w.next(), w.next(), w.next()) {
        (Some("hb"), Some(seq), Some(t), None) => Ok((
            seq.parse()
                .map_err(|e| format!("heartbeat seq '{seq}': {e}"))?,
            t.parse()
                .map_err(|e| format!("heartbeat stamp '{t}': {e}"))?,
        )),
        _ => Err(format!("not a heartbeat: '{}'", text.trim_end())),
    }
}

/// The last heartbeat heard: its sequence number, the sender's stamp, and
/// when it arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    pub seq: u64,
    pub sent_t: u64,
    pub recv_t: u64,
}

/// What the detector does next, at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// No heartbeat yet: nothing to time out; wait for one.
    WaitFirst,
    /// Wait for the next heartbeat at most this many ns.
    Wait(u64),
    /// The timeout passed since the last heartbeat.
    Expired,
}

/// The detector's decision at `now` (read after the wait that preceded
/// it), given the last heartbeat heard and the timeout. Pure.
pub fn next(last: Option<Heard>, now: u64, timeout_ns: u64) -> Next {
    match last {
        None => Next::WaitFirst,
        Some(h) => match (h.recv_t + timeout_ns).checked_sub(now) {
            Some(left) if left > 0 => Next::Wait(left),
            _ => Next::Expired,
        },
    }
}

/// How long the detector waits for the primary's kernel to answer its
/// liveness probe (`probe.rs`) once the timeout passed. It adds to every
/// true failover.
pub const PROBE_DEADLINE: std::time::Duration = std::time::Duration::from_millis(10);
/// Claims refused in a row on an answered probe before the detector
/// claims anyway: a live kernel under a hung supervisor or QEMU must not
/// hold off a failover for ever (a stopgap until TASK-0072's progress
/// check). Each refusal re-arms the full timeout, so with a 50 ms timeout
/// a sender silent for up to about 200 ms is ridden out.
pub const PROBE_MAX_REFUSALS: u32 = 3;

/// The `receiver.log` line of a probe after heartbeat `h` timed out:
/// answered after `rtt_us` (the claim refused, `refusals` in a row now),
/// or not within the deadline. Pure.
pub fn render_probe(h: &Heard, seq: u16, rtt_us: Option<u128>, refusals: u32) -> String {
    match rtt_us {
        Some(us) => format!(
            "probe-answered {seq} rtt-us {us} refusals {refusals} after-heartbeat {} recv-t {}",
            h.seq, h.recv_t
        ),
        None => format!(
            "probe-unanswered {seq} deadline-ms {} after-heartbeat {} recv-t {}",
            PROBE_DEADLINE.as_millis(),
            h.seq,
            h.recv_t
        ),
    }
}

/// The detection line of `receiver.log`, after the stamp.
pub fn render_detected(h: &Heard, timeout_ms: u64) -> String {
    format!(
        "detected last-heartbeat {} sent-t {} recv-t {} timeout-ms {timeout_ms}",
        h.seq, h.sent_t, h.recv_t
    )
}

/// The line of `receiver.log` for a timeout averted because heartbeats
/// waited unread in the socket: the last one heard before, and the
/// newest one read late. Pure.
pub fn render_late(before: &Heard, late: &Heard) -> String {
    format!(
        "late-heartbeat {} sent-t {} read-t {} after-heartbeat {} recv-t {}",
        late.seq, late.sent_t, late.recv_t, before.seq, before.recv_t
    )
}

/// The self-promotion line of `receiver.log`, after the stamp: the
/// generation and every step stamp. Pure.
pub fn render_self_promoted(p: &Promotion) -> String {
    let mut s = format!(
        "self-promoted {} bytes {} start-t {}",
        p.epoch, p.bytes, p.start
    );
    for (k, v) in &p.prepare {
        s.push_str(&format!(" {k} {v}"));
    }
    s.push_str(&format!(
        " incoming-t {} loaded-t {} resaved-t {} cont-t {} announced-t {}",
        p.incoming, p.loaded, p.resaved, p.cont, p.announced
    ));
    s
}

/// The standby's report from `receiver.log`: the `detected` line's
/// [`Heard`] and stamp, and the promotion of the `self-promoted` line
/// (`promoted` is its `cont-t`; `loaded_file` and `resave` are left
/// empty). `None` if the log has no detection. Pure.
pub fn parse_report(log: &str) -> Result<Option<(u64, Heard, Promotion)>> {
    let Some(det) = log.lines().find(|l| l.contains(" detected ")) else {
        return Ok(None);
    };
    let detected_t = stamp(det)?;
    let heard = Heard {
        seq: field(det, "last-heartbeat")?,
        sent_t: field(det, "sent-t")?,
        recv_t: field(det, "recv-t")?,
    };
    let l = log
        .lines()
        .find(|l| l.contains(" self-promoted "))
        .ok_or("receiver.log: detected but no self-promoted line")?;
    let prepare = ["split-detect-ms", "split-redo-ms", "split-blocks-ms"]
        .into_iter()
        .map(|k| Ok((k, field(l, k)?)))
        .collect::<Result<Vec<_>>>()?;
    let cont = field(l, "cont-t")?;
    Ok(Some((
        detected_t,
        heard,
        Promotion {
            epoch: field(l, "self-promoted")?,
            bytes: field(l, "bytes")?,
            start: field(l, "start-t")?,
            prepare,
            incoming: field(l, "incoming-t")?,
            loaded: field(l, "loaded-t")?,
            loaded_file: Default::default(),
            resave: Default::default(),
            resaved: field(l, "resaved-t")?,
            cont,
            promoted: cont,
            announced: field(l, "announced-t")?,
        },
    )))
}

fn stamp(line: &str) -> Result<u64> {
    line.split(' ')
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| format!("receiver.log: no stamp in '{line}'"))
}

/// The number after `key` in a `key value ...` line.
fn field(line: &str, key: &str) -> Result<u64> {
    let mut w = line.split(' ');
    w.by_ref().find(|&k| k == key);
    w.next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("receiver.log: no number after '{key}' in '{line}'"))
}

/// How long a [`Gaps`] window lasts, ns.
pub const GAPS_WINDOW_NS: u64 = 1_000_000_000;

/// The largest gaps between consecutive heartbeats over a window, as
/// sent (the sender's stamps) and as received: a send gap is the
/// sender's thread or host, a receive gap without one the path or the
/// receiver. Logged once per window, so a false detection can be told
/// apart from a slow link.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Gaps {
    start: u64,
    n: u64,
    max_sent: u64,
    max_recv: u64,
}

impl Gaps {
    /// Count heartbeat `h` after `prev`. Returns the window's log line
    /// once it spans [`GAPS_WINDOW_NS`], and starts the next. Pure.
    pub fn add(&mut self, prev: &Heard, h: &Heard) -> Option<String> {
        if self.n == 0 {
            self.start = prev.recv_t;
        }
        self.n += 1;
        self.max_sent = self.max_sent.max(h.sent_t.saturating_sub(prev.sent_t));
        self.max_recv = self.max_recv.max(h.recv_t.saturating_sub(prev.recv_t));
        (h.recv_t.saturating_sub(self.start) >= GAPS_WINDOW_NS).then(|| {
            let line = format!(
                "heartbeat-gaps n {} max-sent-us {} max-recv-us {} until-seq {}",
                self.n,
                self.max_sent / 1000,
                self.max_recv / 1000,
                h.seq
            );
            *self = Gaps::default();
            line
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeats_round_trip_and_junk_is_refused() {
        assert_eq!(parse(render(7, 123).as_bytes()).unwrap(), (7, 123));
        assert!(parse(b"hb 7").is_err());
        assert!(parse(b"hb 7 1 extra").is_err());
        assert!(parse(b"applied 7 1").is_err());
    }

    #[test]
    fn expires_only_after_a_heartbeat_and_the_whole_timeout() {
        let h = Heard {
            seq: 1,
            sent_t: 90,
            recv_t: 100,
        };
        assert_eq!(next(None, 1_000_000, 50), Next::WaitFirst);
        assert_eq!(next(Some(h), 100, 50), Next::Wait(50));
        assert_eq!(next(Some(h), 149, 50), Next::Wait(1));
        assert_eq!(next(Some(h), 150, 50), Next::Expired);
        assert_eq!(next(Some(h), 10_000, 50), Next::Expired);
        // A clock read before the heartbeat's arrival stamp still waits.
        assert_eq!(next(Some(h), 90, 50), Next::Wait(60));
    }

    #[test]
    fn the_report_round_trips() {
        let p = Promotion {
            epoch: 9,
            bytes: 4096,
            start: 10,
            prepare: vec![
                ("split-detect-ms", 10),
                ("split-redo-ms", 12),
                ("split-blocks-ms", 14),
            ],
            incoming: 15,
            loaded: 20,
            loaded_file: Default::default(),
            resave: Default::default(),
            resaved: 30,
            cont: 31,
            promoted: 31,
            announced: 33,
        };
        let h = Heard {
            seq: 4,
            sent_t: 1,
            recv_t: 2,
        };
        let log = format!(
            "bennu-receiver-log 1\n10 {}\n5 applied 9 pages 1 blob 2 recv-t 1 received-t 2 \
             committed-t 3\n33 {}\n",
            render_detected(&h, 50),
            render_self_promoted(&p)
        );
        let (t, got_h, got) = parse_report(&log).unwrap().unwrap();
        assert_eq!((t, got_h), (10, h));
        assert_eq!(
            (got.epoch, got.bytes, got.start, &got.prepare, got.cont),
            (9, 4096, 10, &p.prepare, 31)
        );
        assert_eq!((got.incoming, got.loaded, got.resaved), (15, 20, 30));
        assert_eq!(got.announced, 33);
        assert!(parse_report("bennu-receiver-log 1\n").unwrap().is_none());
        assert!(parse_report("10 detected last-heartbeat 1 sent-t 1 recv-t 1\n").is_err());
    }

    #[test]
    fn gaps_report_the_largest_send_and_receive_gap_per_window() {
        let hb = |seq, sent_t, recv_t| Heard {
            seq,
            sent_t,
            recv_t,
        };
        let mut g = Gaps::default();
        let ms = 1_000_000;
        assert_eq!(g.add(&hb(1, 0, ms), &hb(2, 10 * ms, 11 * ms)), None);
        // The sender kept time, the path held one for 60 ms.
        assert_eq!(
            g.add(&hb(2, 10 * ms, 11 * ms), &hb(3, 20 * ms, 71 * ms)),
            None
        );
        let line = g.add(&hb(3, 20 * ms, 71 * ms), &hb(4, 30 * ms, 1001 * ms));
        assert_eq!(
            line.as_deref(),
            Some("heartbeat-gaps n 3 max-sent-us 10000 max-recv-us 930000 until-seq 4")
        );
        assert_eq!(g, Gaps::default());
    }
}
