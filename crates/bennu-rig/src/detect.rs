//! Failure detection on the replication link (PRD open
//! decision 3), pure core. The supervisor sends a heartbeat datagram every
//! period on its own UDP socket (`supervisor.rs`); the receiver's detector
//! (`receiver.rs`) promotes the standby once the primary stops making
//! progress while it holds a generation. Heartbeats travel apart from the
//! batches, so a long batch never delays one.
//!
//! A heartbeat proves the supervisor's heartbeat thread runs. It also
//! carries `qemu-stall-us` ([`Stall`]): how long a liveness query QEMU
//! has not answered went without QEMU making progress, on the sender's
//! clock. QEMU's main loop answers whether or not the guest is busy, so
//! an idle guest is not hung; one that runs or waits for a CPU is busy or
//! starved, not hung. The primary counts as dead when either stops:
//! - heartbeats stop for the timeout and the primary's kernel does not
//!   answer the probe, or stays silent for [`SILENT_BOUND`] although it
//!   answers (a hung supervisor);
//! - a heartbeat reports QEMU stalled for [`QEMU_STALL`] (a hung QEMU
//!   under a live supervisor), or a [`notice`] that the primary steps
//!   down (QEMU gone, its monitor closed; or its client uplink down),
//!   which is asked at once.
//!
//! Each is only a suspicion, put to the witness while the standby still
//! applies: it grants only if it has not heard the primary for the
//! timeout either, on its own path (`witness::decide`, PRD decision 15).
//! The probe stays in front of it: a kernel that answers refuses a
//! sender stall that silenced both heartbeats, and a replication burst
//! that eats the probe as well is refused by the witness.
//!
//! The receiver logs `<t> detected ...` and `<t> self-promoted ...`
//! ([`render_self_promoted`]): the standby's own report, kept for the
//! timing split only. The rig never takes it as evidence that the standby
//! promoted; that comes from the standby's RARP in the capture.

use crate::phase::Phase;
use crate::promote::Promotion;
use crate::rig::Result;

/// One heartbeat datagram: sequence number, the sender's stamp, how long
/// QEMU has been stalled ([`Stall`]; 0: not), and the primary's phase
/// ([`Phase`]). Pure.
pub fn render(seq: u64, sent_t: u64, qemu_stall_us: u64, phase: Phase) -> String {
    format!("hb {seq} {sent_t} {qemu_stall_us} {}\n", phase.word())
}

/// A heartbeat as sent: `(seq, sent_t, qemu_stall_us, phase)`.
pub type Beat = (u64, u64, u64, Phase);

/// The [`Beat`] of a heartbeat datagram. Pure.
pub fn parse(datagram: &[u8]) -> Result<Beat> {
    let text = std::str::from_utf8(datagram).map_err(|e| format!("heartbeat: {e}"))?;
    let num = |what: &str, v: &str| {
        v.parse::<u64>()
            .map_err(|e| format!("heartbeat {what} '{v}': {e}"))
    };
    let w: Vec<&str> = text.trim_end().split(' ').collect();
    match w[..] {
        ["hb", seq, t, stall, phase] => Ok((
            num("seq", seq)?,
            num("stamp", t)?,
            num("qemu-stall", stall)?,
            Phase::parse(phase)?,
        )),
        _ => Err(format!("not a heartbeat: '{}'", text.trim_end())),
    }
}

/// The last heartbeat heard: its sequence number, the sender's stamp, when
/// it arrived, and the QEMU stall it reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    pub seq: u64,
    pub sent_t: u64,
    pub recv_t: u64,
    pub qemu_stall_us: u64,
    pub phase: Phase,
}

impl Heard {
    pub fn new((seq, sent_t, qemu_stall_us, phase): Beat, recv_t: u64) -> Heard {
        Heard {
            seq,
            sent_t,
            recv_t,
            qemu_stall_us,
            phase,
        }
    }
}

/// Scheduler counters the sender samples at each heartbeat
/// (`/proc/<pid>/task/<tid>/schedstat`, ns): QEMU's main thread, which
/// answers the liveness query (time on a CPU plus time waiting for one);
/// the vCPU thread (waiting for a CPU only: the main loop may wait for the
/// lock a starved vCPU holds; its CPU time would hide a hung main loop
/// under a busy guest); the liveness thread (waiting for a CPU: a reply it
/// has not read yet).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub qemu_busy_ns: u64,
    pub vcpu_wait_ns: u64,
    pub liveness_wait_ns: u64,
}

/// A counter of [`Progress`] that grew this much since the last sample
/// shows the thread ran or wanted to. A stopped or blocked thread adds 0.
pub const PROGRESS_MIN_NS: u64 = 1_000_000;

/// How long a liveness query has been outstanding without progress: only
/// samples at which no [`Progress`] counter grew by [`PROGRESS_MIN_NS`]
/// count, so a busy or CPU-starved QEMU never adds up, while a stopped or
/// deadlocked one does. A run of 150 ms by unanswered time alone failed
/// over a live, starved primary at load ~100 (`eval/comparison.md`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stall {
    last: Option<Progress>,
    since: Option<u64>,
}

impl Stall {
    /// Sample `p` at `now` with a query `outstanding` or not; returns the
    /// stall, us. Pure.
    pub fn step(&mut self, now: u64, outstanding: bool, p: Progress) -> u64 {
        let grew = |a: u64, b: u64| a.saturating_sub(b) >= PROGRESS_MIN_NS;
        let moved = self.last.is_none_or(|l| {
            grew(p.qemu_busy_ns, l.qemu_busy_ns)
                || grew(p.vcpu_wait_ns, l.vcpu_wait_ns)
                || grew(p.liveness_wait_ns, l.liveness_wait_ns)
        });
        self.last = Some(p);
        if !outstanding || moved {
            self.since = None;
            return 0;
        }
        let since = *self.since.get_or_insert(now);
        now.saturating_sub(since) / 1000
    }
}

pub use crate::timers::{PROBE_DEADLINE, QEMU_STALL, SILENT_BOUND};

/// The `qemu-stall-us` of a heartbeat that says QEMU is gone: the
/// supervisor saw its monitor close, so the process ended (TASK-0133). A
/// dead QEMU is stalled for good, so a reader that knows only stalls
/// (the witness's arrival minus the stall) already takes it as long
/// silent.
pub const QEMU_GONE: u64 = u64::MAX;

/// The `qemu-stall-us` of a heartbeat that says the supervisor stepped
/// down on a dead client uplink (TASK-0183, `uplink.rs`). Read as
/// [`QEMU_GONE`] is, except that an uplink may come back: a later live
/// beat is heard again, as a new supervisor's is after a gone QEMU.
pub const UPLINK_GONE: u64 = u64::MAX - 1;

/// Whether heartbeat `h` reports a hung QEMU ([`QEMU_STALL`]), or a
/// stepped-down primary ([`notice`]). Pure.
pub fn qemu_stalled(h: &Heard) -> bool {
    u128::from(h.qemu_stall_us) >= QEMU_STALL.as_micros()
}

/// The notice a heartbeat's `qemu-stall-us` carries, if any: the primary
/// steps down because QEMU is gone ([`QEMU_GONE`]) or its client uplink
/// is ([`UPLINK_GONE`]). The standby asks the witness at once, and the
/// witness takes the node as long silent at once; both then decide as
/// after a silence (the witness fences before it grants). Pure.
pub fn notice(qemu_stall_us: u64) -> Option<Cause> {
    match qemu_stall_us {
        QEMU_GONE => Some(Cause::QemuGone),
        UPLINK_GONE => Some(Cause::UplinkDown),
        _ => None,
    }
}

/// The heartbeat to keep as the last heard when `h` arrives after
/// `last`: `h`, unless `last` was a [`notice`] and `h` was sent no later
/// (datagrams from two sender threads may cross): only a later beat
/// withdraws a notice. Pure.
pub fn newest(last: Option<Heard>, h: Heard) -> Heard {
    match last {
        Some(l) if notice(l.qemu_stall_us).is_some() && h.sent_t <= l.sent_t => l,
        _ => h,
    }
}

/// Whether an answered probe at `now` may still refuse the claim: the
/// primary was heard (`h`) less than [`SILENT_BOUND`] ago. Pure.
pub fn may_refuse(h: &Heard, now: u64) -> bool {
    u128::from(now.saturating_sub(h.recv_t)) < SILENT_BOUND.as_nanos()
}

/// Why the detector declared the primary dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// Heartbeats stopped and the probe went unanswered (or no probe).
    Silent,
    /// Heartbeats stopped for [`SILENT_BOUND`] while the kernel answered.
    SilentBound,
    /// A heartbeat reported QEMU unanswered for [`QEMU_STALL`].
    QemuStalled,
    /// A heartbeat said QEMU is gone ([`QEMU_GONE`]): asked at once.
    QemuGone,
    /// A heartbeat said the primary's client uplink is down
    /// ([`UPLINK_GONE`]): asked at once.
    UplinkDown,
}

impl Cause {
    pub fn word(self) -> &'static str {
        match self {
            Cause::Silent => "silent",
            Cause::SilentBound => "silent-bound",
            Cause::QemuStalled => "qemu-stalled",
            Cause::QemuGone => "qemu-gone",
            Cause::UplinkDown => "primary-uplink-down",
        }
    }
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

/// The `receiver.log` line of a probe after heartbeat `h` timed out:
/// answered after `rtt_us` (not put to the witness), or not within the
/// deadline. Pure.
pub fn render_probe(h: &Heard, seq: u16, rtt_us: Option<u128>) -> String {
    match rtt_us {
        Some(us) => format!(
            "probe-answered {seq} rtt-us {us} after-heartbeat {} recv-t {}",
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

/// The `receiver.log` line of a timeout about to be put to the witness
/// (the same fields as `detected`). Pure.
pub fn render_suspected(h: &Heard, timeout_ms: u64, cause: Cause) -> String {
    render_detected(h, timeout_ms, cause).replacen("detected", "suspected", 1)
}

/// The detection line of `receiver.log`, after the stamp.
pub fn render_detected(h: &Heard, timeout_ms: u64, cause: Cause) -> String {
    format!(
        "detected last-heartbeat {} sent-t {} recv-t {} timeout-ms {timeout_ms} qemu-stall-us {} \
         primary-phase {} cause {}",
        h.seq,
        h.sent_t,
        h.recv_t,
        h.qemu_stall_us,
        h.phase.word(),
        cause.word()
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
        qemu_stall_us: field(det, "qemu-stall-us")?,
        phase: word_field(det, "primary-phase").and_then(Phase::parse)?,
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
            resave: None,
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
fn word_field<'a>(line: &'a str, key: &str) -> Result<&'a str> {
    let mut w = line.split(' ');
    w.by_ref().find(|&k| k == key);
    w.next()
        .ok_or_else(|| format!("receiver.log: no word after '{key}' in '{line}'"))
}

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
/// apart from a slow link. Also the largest QEMU stall reported
/// ([`QEMU_STALL`] is judged against it).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Gaps {
    start: u64,
    n: u64,
    max_sent: u64,
    max_recv: u64,
    max_qemu_stall_us: u64,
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
        self.max_qemu_stall_us = self.max_qemu_stall_us.max(h.qemu_stall_us);
        (h.recv_t.saturating_sub(self.start) >= GAPS_WINDOW_NS).then(|| {
            let line = format!(
                "heartbeat-gaps n {} max-sent-us {} max-recv-us {} max-qemu-stall-us {} \
                 until-seq {}",
                self.n,
                self.max_sent / 1000,
                self.max_recv / 1000,
                self.max_qemu_stall_us,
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

    fn heard(seq: u64, sent_t: u64, recv_t: u64, qemu_stall_us: u64) -> Heard {
        Heard::new((seq, sent_t, qemu_stall_us, Phase::Protected), recv_t)
    }

    #[test]
    fn heartbeats_round_trip_and_junk_is_refused() {
        assert_eq!(
            parse(render(7, 123, 45, Phase::Seeding).as_bytes()).unwrap(),
            (7, 123, 45, Phase::Seeding)
        );
        assert!(parse(b"hb 7 1").is_err());
        assert!(parse(b"hb 7 1 2").is_err());
        assert!(parse(b"hb 7 1 2 seeding extra").is_err());
        assert!(parse(b"hb 7 1 2 sole").is_err());
        assert!(parse(b"hb 7 1 -2").is_err());
        assert!(parse(b"applied 7 1 2").is_err());
    }

    #[test]
    fn expires_only_after_a_heartbeat_and_the_whole_timeout() {
        let h = heard(1, 90, 100, 0);
        assert_eq!(next(None, 1_000_000, 50), Next::WaitFirst);
        assert_eq!(next(Some(h), 100, 50), Next::Wait(50));
        assert_eq!(next(Some(h), 149, 50), Next::Wait(1));
        assert_eq!(next(Some(h), 150, 50), Next::Expired);
        assert_eq!(next(Some(h), 10_000, 50), Next::Expired);
        // A clock read before the heartbeat's arrival stamp still waits.
        assert_eq!(next(Some(h), 90, 50), Next::Wait(60));
    }

    #[test]
    fn a_qemu_stall_at_the_bound_is_a_hung_qemu() {
        let bound = u64::try_from(QEMU_STALL.as_micros()).unwrap();
        assert!(!qemu_stalled(&heard(1, 0, 0, 0)));
        assert!(!qemu_stalled(&heard(1, 0, 0, bound - 1)));
        assert!(qemu_stalled(&heard(1, 0, 0, bound)));
    }

    #[test]
    fn a_gone_heartbeat_is_stalled_and_outlives_older_ones() {
        let gone = heard(5, 100, 110, QEMU_GONE);
        assert_eq!(notice(QEMU_GONE), Some(Cause::QemuGone));
        assert!(qemu_stalled(&gone));
        assert_eq!(notice(0), None);
        assert_eq!(notice(u64::try_from(QEMU_STALL.as_micros()).unwrap()), None);
        let wire = render(5, 100, QEMU_GONE, Phase::Protected);
        assert_eq!(parse(wire.as_bytes()).unwrap().2, QEMU_GONE);
        // A beat sent before the gone one, arriving after it, is dropped.
        assert_eq!(newest(Some(gone), heard(4, 99, 120, 0)), gone);
        assert_eq!(newest(Some(gone), heard(5, 100, 120, 0)), gone);
        // A later sender (a new supervisor) is heard again.
        let later = heard(1, 101, 130, 0);
        assert_eq!(newest(Some(gone), later), later);
        // Without a gone beat the arrival order rules.
        let older = heard(3, 50, 140, 0);
        assert_eq!(newest(Some(heard(4, 90, 100, 0)), older), older);
        assert_eq!(newest(None, older), older);
    }

    #[test]
    fn an_uplink_notice_is_asked_at_once_and_withdrawn_by_a_later_beat() {
        let down = heard(7, 200, 210, UPLINK_GONE);
        assert_eq!(notice(UPLINK_GONE), Some(Cause::UplinkDown));
        assert!(qemu_stalled(&down));
        let wire = render(7, 200, UPLINK_GONE, Phase::Protected);
        assert_eq!(parse(wire.as_bytes()).unwrap().2, UPLINK_GONE);
        // A beat sent before the notice, arriving after it, is dropped;
        // one sent after it (the carrier came back) withdraws it.
        assert_eq!(newest(Some(down), heard(6, 199, 220, 0)), down);
        let back = heard(8, 201, 230, 0);
        assert_eq!(newest(Some(down), back), back);
    }

    #[test]
    fn only_an_outstanding_query_without_progress_counts_as_a_stall() {
        let ms = 1_000_000;
        let p = |busy, vcpu, live| Progress {
            qemu_busy_ns: busy,
            vcpu_wait_ns: vcpu,
            liveness_wait_ns: live,
        };
        let mut s = Stall::default();
        // The first sample has nothing to compare: no stall yet.
        assert_eq!(s.step(0, true, p(0, 0, 0)), 0);
        // Stopped: nothing grows; the stall runs from the first such sample.
        assert_eq!(s.step(10 * ms, true, p(0, 0, 0)), 0);
        assert_eq!(s.step(20 * ms, true, p(ms - 1, 0, 0)), 10_000);
        assert_eq!(s.step(30 * ms, true, p(ms - 1, 0, 0)), 20_000);
        // QEMU's main thread ran or waited for a CPU: busy or starved.
        assert_eq!(s.step(40 * ms, true, p(2 * ms, 0, 0)), 0);
        assert_eq!(s.step(50 * ms, true, p(2 * ms, 0, 0)), 0);
        assert_eq!(s.step(60 * ms, true, p(2 * ms, 0, 0)), 10_000);
        // The vCPU thread (maybe holding the lock) waited for a CPU.
        assert_eq!(s.step(70 * ms, true, p(2 * ms, ms, 0)), 0);
        assert_eq!(s.step(80 * ms, true, p(2 * ms, ms, 0)), 0);
        // The liveness thread waited for a CPU: the reply may be unread.
        assert_eq!(s.step(90 * ms, true, p(2 * ms, ms, 3 * ms)), 0);
        assert_eq!(s.step(100 * ms, true, p(2 * ms, ms, 3 * ms)), 0);
        assert_eq!(s.step(110 * ms, true, p(2 * ms, ms, 3 * ms)), 10_000);
        // No query outstanding: an idle QEMU is not stalled.
        assert_eq!(s.step(120 * ms, false, p(2 * ms, ms, 3 * ms)), 0);
        assert_eq!(s.step(130 * ms, false, p(2 * ms, ms, 3 * ms)), 0);
        // A counter read as 0 (thread gone) never counts as progress.
        assert_eq!(s.step(140 * ms, true, p(0, 0, 0)), 0);
        assert_eq!(s.step(150 * ms, true, p(0, 0, 0)), 10_000);
    }

    #[test]
    fn an_answered_probe_refuses_only_within_the_silent_bound() {
        let bound = u64::try_from(SILENT_BOUND.as_nanos()).unwrap();
        let h = heard(1, 0, 1_000, 0);
        assert!(may_refuse(&h, 1_000));
        assert!(may_refuse(&h, 1_000 + bound - 1));
        assert!(!may_refuse(&h, 1_000 + bound));
        // A clock read before the arrival stamp is no silence at all.
        assert!(may_refuse(&h, 0));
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
            resave: None,
            resaved: 30,
            cont: 31,
            promoted: 31,
            announced: 33,
        };
        let h = heard(4, 1, 2, 160_000);
        let log = format!(
            "bennu-receiver-log 1\n10 {}\n5 applied 9 pages 1 blob 2 recv-t 1 received-t 2 \
             committed-t 3\n33 {}\n",
            render_detected(&h, 50, Cause::QemuStalled),
            render_self_promoted(&p)
        );
        assert!(log.contains(" primary-phase protected cause qemu-stalled\n"));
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
    fn gaps_report_the_largest_send_and_receive_gap_and_qemu_stall_per_window() {
        let mut g = Gaps::default();
        let ms = 1_000_000;
        assert_eq!(
            g.add(&heard(1, 0, ms, 0), &heard(2, 10 * ms, 11 * ms, 40)),
            None
        );
        // The sender kept time, the path held one for 60 ms; QEMU was
        // stalled 7 ms.
        assert_eq!(
            g.add(
                &heard(2, 10 * ms, 11 * ms, 40),
                &heard(3, 20 * ms, 71 * ms, 7_000)
            ),
            None
        );
        let line = g.add(
            &heard(3, 20 * ms, 71 * ms, 7_000),
            &heard(4, 30 * ms, 1001 * ms, 0),
        );
        assert_eq!(
            line.as_deref(),
            Some(
                "heartbeat-gaps n 3 max-sent-us 10000 max-recv-us 930000 max-qemu-stall-us 7000 \
                 until-seq 4"
            )
        );
        assert_eq!(g, Gaps::default());
    }
}
