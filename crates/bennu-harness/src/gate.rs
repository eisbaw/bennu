//! Output gate evidence and its oracle (acceptance/FORMATS.md, "Gate log",
//! "Gate frames", "Gate verdict"). Pure: the rig writes the files, the
//! oracle reads only them, so a gate run is re-judged from its directory.
//!
//! The question the oracle answers is PRD invariant 1 for the network: no
//! frame left the gated node before the standby committed the epoch that
//! produced it. Epochs are delimited by the supervisor's `cont` stamps (taken
//! just before the guest resumes): a frame first seen at the emitter after
//! `cont E-1` and not after `cont E` was produced by the state of epoch E,
//! and may reach the switch only after `ack E`. `cont`, not `stop`, is the
//! boundary: a frame sent before the stop can be seen at the emitter after
//! it and still be counted into epoch E by the gate, which is correct.
//!
//! With `acks` (the standby's own stamps of the acks it sent), "after
//! ack E" means after the standby's stamp, not the supervisor's `ack`
//! line: the frames are judged against the standby, never against what
//! the primary says it released or was told.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;

use crate::text::{self, CLOCK, Doc, ParseError};

pub const LOG_MAGIC: &str = "bennu-gate-log";
pub const FRAMES_MAGIC: &str = "bennu-gate-frames";
pub const VERDICT_MAGIC: &str = "bennu-gate-verdict";
pub const ACKS_MAGIC: &str = "bennu-gate-acks";
pub const VERSION: u32 = 1;

/// Supervisor steps of one epoch, in protocol order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// The guest is stopped: the end of epoch E's running window.
    Stop,
    /// The gate closed epoch E (`tc ... plug block` returned).
    Block,
    /// Stamped just before the guest resumes: later frames are epoch E+1.
    Cont,
    /// The standby confirmed it holds the state of epoch E.
    Ack,
    /// Stamped just before the gate is told to release epoch E.
    Release,
}

impl Mark {
    pub const ALL: [Mark; 5] = [
        Mark::Stop,
        Mark::Block,
        Mark::Cont,
        Mark::Ack,
        Mark::Release,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Mark::Stop => "stop",
            Mark::Block => "block",
            Mark::Cont => "cont",
            Mark::Ack => "ack",
            Mark::Release => "release",
        }
    }

    fn parse(s: &str) -> Option<Mark> {
        Mark::ALL.into_iter().find(|m| m.as_str() == s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateEvent {
    /// The plug qdisc was installed; it starts blocked, and every frame
    /// after this belongs to some epoch.
    Install {
        t: u64,
    },
    Epoch {
        t: u64,
        mark: Mark,
        epoch: u64,
    },
    /// The gate was opened for good (`release_indefinite`): everything
    /// still held leaves, without a commit.
    Open {
        t: u64,
    },
    /// The queue starts passing frames and holds from here on (TASK-0135):
    /// frames of epoch 1 first seen at the emitter before it are
    /// unprotected (no generation existed yet), so they may leave at any
    /// time. Without it the gate holds from install.
    Hold {
        t: u64,
    },
    /// PoC-G: the supervisor keeps up to `k` closed epochs unreleased;
    /// only right after `install` (without it, one).
    InFlight {
        t: u64,
        k: u64,
    },
}

impl GateEvent {
    pub fn t(&self) -> u64 {
        match self {
            GateEvent::Install { t }
            | GateEvent::Epoch { t, .. }
            | GateEvent::Open { t }
            | GateEvent::Hold { t }
            | GateEvent::InFlight { t, .. } => *t,
        }
    }

    pub fn line(&self) -> String {
        match self {
            GateEvent::Install { t } => format!("{t} install\n"),
            GateEvent::Epoch { t, mark, epoch } => format!("{t} {} {epoch}\n", mark.as_str()),
            GateEvent::Open { t } => format!("{t} open\n"),
            GateEvent::Hold { t } => format!("{t} hold\n"),
            GateEvent::InFlight { t, k } => format!("{t} inflight {k}\n"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateLog {
    /// The node whose uplink is gated.
    pub node: String,
    /// The plug's byte limit.
    pub limit: u64,
    /// Events with their line numbers.
    pub events: Vec<(usize, GateEvent)>,
}

/// The header a writer starts `gate.log` with.
pub fn log_header(node: &str, limit: u64) -> String {
    format!("{LOG_MAGIC} {VERSION}\nclock {CLOCK}\nnode {node}\nlimit {limit}\n")
}

impl GateLog {
    pub fn parse(text: &str, file: &str) -> Result<GateLog, ParseError> {
        let mut doc = Doc::new(text, file, LOG_MAGIC, VERSION)?;
        clock_line(&mut doc)?;
        let (no, node) = doc.keyed("node")?;
        let node = text::parse_name(node).map_err(|e| doc.err(no, e))?;
        let (no, limit) = doc.keyed("limit")?;
        let limit = text::parse_u64(limit).map_err(|e| doc.err(no, e))?;
        let mut events = Vec::new();
        while let Some((no, line)) = doc.next_line() {
            let bad = |m: &str| doc.err(no, format!("{m}: '{line}'"));
            let ev = match line.split(' ').collect::<Vec<_>>()[..] {
                [t, "install"] => GateEvent::Install {
                    t: text::parse_u64(t).map_err(|e| bad(&e))?,
                },
                [t, "hold"] => GateEvent::Hold {
                    t: text::parse_u64(t).map_err(|e| bad(&e))?,
                },
                [t, "open"] => GateEvent::Open {
                    t: text::parse_u64(t).map_err(|e| bad(&e))?,
                },
                [t, "inflight", k] => GateEvent::InFlight {
                    t: text::parse_u64(t).map_err(|e| bad(&e))?,
                    k: text::parse_u64(k).map_err(|e| bad(&e))?,
                },
                [t, m, e] => GateEvent::Epoch {
                    t: text::parse_u64(t).map_err(|e| bad(&e))?,
                    mark: Mark::parse(m).ok_or_else(|| bad("unknown event"))?,
                    epoch: text::parse_u64(e).map_err(|e| bad(&e))?,
                },
                _ => {
                    return Err(bad(
                        "expected '<t> install', '<t> hold', '<t> open' or '<t> <step> <epoch>'",
                    ));
                }
            };
            events.push((no, ev));
        }
        Ok(GateLog {
            node,
            limit,
            events,
        })
    }
}

fn clock_line(doc: &mut Doc) -> Result<(), ParseError> {
    let (no, clock) = doc.keyed("clock")?;
    if clock != CLOCK {
        return Err(doc.err(no, format!("clock '{clock}', expected '{CLOCK}'")));
    }
    Ok(())
}

/// Which capture point saw a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Where the guest's frames enter the node (its tap), before the gate.
    Emit,
    /// The switch-side port of the gated uplink, after the gate.
    Switch,
}

impl Side {
    fn as_str(self) -> &'static str {
        match self {
            Side::Emit => "emit",
            Side::Switch => "switch",
        }
    }
}

/// One captured frame. `id` is a hash of the captured bytes: the gate
/// forwards frames unchanged, so the same frame has the same id on both
/// sides, and identical frames are told apart by order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub t: u64,
    pub id: u64,
    pub desc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frames {
    pub emit: Vec<Frame>,
    pub switch: Vec<Frame>,
}

impl Frames {
    pub fn parse(text: &str, file: &str) -> Result<Frames, ParseError> {
        let mut doc = Doc::new(text, file, FRAMES_MAGIC, VERSION)?;
        clock_line(&mut doc)?;
        let mut out = Frames::default();
        while let Some((no, line)) = doc.next_line() {
            let bad = |m: &str| doc.err(no, format!("{m}: '{line}'"));
            let p = text::tokens(line, 4, true)
                .ok_or_else(|| bad("expected '<t> emit|switch <id> <desc>'"))?;
            let frame = Frame {
                t: text::parse_u64(p[0]).map_err(|e| bad(&e))?,
                id: text::parse_nonce(p[2]).map_err(|e| bad(&e))?,
                desc: p[3].to_string(),
            };
            match p[1] {
                "emit" => out.emit.push(frame),
                "switch" => out.switch.push(frame),
                _ => return Err(bad("side must be 'emit' or 'switch'")),
            }
        }
        Ok(out)
    }

    /// Both sides, merged in time order (emit first on a tie).
    pub fn render(&self) -> String {
        let mut all: Vec<(Side, &Frame)> = self
            .emit
            .iter()
            .map(|f| (Side::Emit, f))
            .chain(self.switch.iter().map(|f| (Side::Switch, f)))
            .collect();
        all.sort_by_key(|(s, f)| (f.t, *s == Side::Switch));
        let mut out = format!("{FRAMES_MAGIC} {VERSION}\nclock {CLOCK}\n");
        for (side, f) in all {
            let _ = writeln!(
                out,
                "{} {} {} {}",
                f.t,
                side.as_str(),
                text::fmt_nonce(f.id),
                text::one_line(&f.desc)
            );
        }
        out
    }
}

/// The standby's acks (`acks`): epoch to the standby's stamp, taken just
/// before it sent the ack.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Acks {
    pub at: BTreeMap<u64, u64>,
}

impl Acks {
    /// Lines `<t> ack <E>`: stamps never go back, epochs go up.
    pub fn parse(text: &str, file: &str) -> Result<Acks, ParseError> {
        let mut doc = Doc::new(text, file, ACKS_MAGIC, VERSION)?;
        clock_line(&mut doc)?;
        let mut out = Acks::default();
        let (mut last_t, mut last_e) = (0, 0);
        while let Some((no, line)) = doc.next_line() {
            let bad = |m: &str| doc.err(no, format!("{m}: '{line}'"));
            let [t, "ack", e] = line.split(' ').collect::<Vec<_>>()[..] else {
                return Err(bad("expected '<t> ack <epoch>'"));
            };
            let t = text::parse_u64(t).map_err(|e| bad(&e))?;
            let e = text::parse_u64(e).map_err(|e| bad(&e))?;
            if t < last_t {
                return Err(bad("stamp before the previous one"));
            }
            if e <= last_e {
                return Err(bad("epochs must go up"));
            }
            (last_t, last_e) = (t, e);
            out.at.insert(e, t);
        }
        Ok(out)
    }

    /// The file for `acks` (epoch, stamp), in that order.
    pub fn render(acks: &[(u64, u64)]) -> String {
        let mut out = format!("{ACKS_MAGIC} {VERSION}\nclock {CLOCK}\n");
        for (e, t) in acks {
            let _ = writeln!(out, "{t} ack {e}");
        }
        out
    }
}

/// FNV-1a, 64 bit: the frame id of [`Frame`]. Not cryptographic; it only
/// has to tell the frames of one run apart.
pub fn frame_id(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Code {
    /// A frame reached the switch before its epoch was committed.
    EarlyFrame,
    /// A frame of a released epoch never reached the switch (dropped).
    MissingFrame,
    /// A frame reached the switch that the emitter never sent: a path
    /// around the gate, or a capture that lost frames.
    UnknownFrame,
    /// An epoch was released before (or without) its ack.
    ReleaseBeforeAck,
    /// A second epoch was closed while one was still in flight: sch_plug
    /// then loses the first epoch's boundary.
    SecondBlockInFlight,
    /// The gate closed an epoch while the guest ran (no stop before the
    /// block, or the guest resumed before it), so frames produced after
    /// the cut can be released with the epoch.
    BlockWhileRunning,
    /// The evidence does not parse or is inconsistent.
    BadEvidence,
    /// No frame was held across a committed release: proves nothing.
    Vacuous,
}

impl Code {
    pub const ALL: [Code; 8] = [
        Code::EarlyFrame,
        Code::MissingFrame,
        Code::UnknownFrame,
        Code::ReleaseBeforeAck,
        Code::SecondBlockInFlight,
        Code::BlockWhileRunning,
        Code::BadEvidence,
        Code::Vacuous,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Code::EarlyFrame => "early-frame",
            Code::MissingFrame => "missing-frame",
            Code::UnknownFrame => "unknown-frame",
            Code::ReleaseBeforeAck => "release-before-ack",
            Code::SecondBlockInFlight => "second-block-in-flight",
            Code::BlockWhileRunning => "block-while-running",
            Code::BadEvidence => "bad-evidence",
            Code::Vacuous => "vacuous",
        }
    }

    pub fn parse(s: &str) -> Option<Code> {
        Code::ALL.into_iter().find(|c| c.as_str() == s)
    }

    fn invalid(self) -> bool {
        matches!(self, Code::BadEvidence | Code::Vacuous)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    pub code: Code,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pass,
    Fail,
    Invalid,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Pass => "PASS",
            Kind::Fail => "FAIL",
            Kind::Invalid => "INVALID",
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            Kind::Pass => 0,
            Kind::Fail => 1,
            Kind::Invalid => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GateVerdict {
    pub reasons: Vec<Reason>,
    /// Epochs with an ack and a release.
    pub committed: u64,
    /// Frames seen at the emitter after install.
    pub emitted: u64,
    /// Of those, frames that reached the switch.
    pub at_switch: u64,
    /// Frames still in the gate at the end: of an epoch neither released
    /// nor opened.
    pub held: u64,
}

impl GateVerdict {
    fn invalid(detail: String) -> GateVerdict {
        GateVerdict {
            reasons: vec![Reason {
                code: Code::BadEvidence,
                detail,
            }],
            ..GateVerdict::default()
        }
    }

    pub fn kind(&self) -> Kind {
        if self.reasons.is_empty() {
            Kind::Pass
        } else if self.reasons.iter().any(|r| r.code.invalid()) {
            Kind::Invalid
        } else {
            Kind::Fail
        }
    }

    pub fn render(&self) -> String {
        let mut out = format!(
            "{VERDICT_MAGIC} {VERSION}\nverdict {}\n",
            self.kind().as_str()
        );
        for r in &self.reasons {
            let _ = writeln!(
                out,
                "reason {} {}",
                r.code.as_str(),
                text::one_line(&r.detail)
            );
        }
        let _ = write!(
            out,
            "committed {}\nemitted {}\nat-switch {}\nheld {}\n",
            self.committed, self.emitted, self.at_switch, self.held
        );
        out
    }

    /// Reason codes in order, each once: what `gate.expected` compares.
    pub fn codes(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for r in &self.reasons {
            if !out.contains(&r.code.as_str()) {
                out.push(r.code.as_str());
            }
        }
        out
    }
}

/// Stamps of one epoch's steps, from the log.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Epoch {
    pub stop: Option<u64>,
    pub block: Option<u64>,
    pub cont: Option<u64>,
    pub ack: Option<u64>,
    pub release: Option<u64>,
    /// Closed by an `open` at this stamp, not by a cut: its end, as `cont`
    /// ends a cut's epoch.
    pub open: Option<u64>,
}

impl Epoch {
    /// The stamp after which frames count into the next epoch.
    fn end(&self) -> Option<u64> {
        self.cont.or(self.open)
    }
}

impl Epoch {
    fn slot(&mut self, m: Mark) -> &mut Option<u64> {
        match m {
            Mark::Stop => &mut self.stop,
            Mark::Block => &mut self.block,
            Mark::Cont => &mut self.cont,
            Mark::Ack => &mut self.ack,
            Mark::Release => &mut self.release,
        }
    }
}

/// An `open`: it closes the epoch filling at it (`closed`, as the queue's
/// switch off does), and every frame of the epochs up to `closed` may
/// leave from `t` on. So may the frames of the epoch after it, which fills
/// while the gate is open, unless a `hold` follows (`held_again`, a
/// re-protection, TASK-0138): from that hold on they wait for its ack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open {
    pub t: u64,
    pub closed: u64,
    pub held_again: bool,
}

impl Open {
    /// Whether this open lets out every frame of epoch `e`.
    fn covers(&self, e: u64) -> bool {
        e <= self.closed || (e == self.closed + 1 && !self.held_again)
    }
}

/// A `hold`: the queue holds from `t` on; `filling` was filling at it, and
/// `after_open` says whether it re-protects after an `open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    pub t: u64,
    pub filling: u64,
    pub after_open: bool,
}

/// The log as epochs, plus the protocol violations found on the way.
pub struct Timeline {
    pub install: u64,
    /// Each `open` (unprotected, PRD decision 15).
    pub opens: Vec<Open>,
    /// Each `hold`. None: held from install.
    pub holds: Vec<Hold>,
    /// Index 0 is epoch 1.
    pub epochs: Vec<Epoch>,
    pub violations: Vec<Reason>,
}

impl Timeline {
    pub fn epoch(&self, e: u64) -> Option<&Epoch> {
        usize::try_from(e - 1).ok().and_then(|i| self.epochs.get(i))
    }

    /// Epoch of a frame first seen at the emitter at `t`: one more than
    /// the number of epoch ends (`cont`, or the `open` that closed it)
    /// strictly before it.
    pub fn epoch_of(&self, t: u64) -> u64 {
        1 + self
            .epochs
            .iter()
            .filter(|e| e.end().is_some_and(|c| c < t))
            .count() as u64
    }

    /// The stamp after which a frame of epoch `e` may reach the switch:
    /// the earlier of its ack (the standby's, given `acks`) and the open
    /// that lets it out; `None` if it may not leave at all.
    fn may_leave_after(&self, e: u64, acks: Option<&Acks>) -> Option<(&'static str, u64)> {
        let ack = match acks {
            Some(a) => a.at.get(&e).map(|&t| ("standby ack", t)),
            None => self.epoch(e).and_then(|x| x.ack).map(|t| ("ack", t)),
        };
        let open = self.opened(e).map(|t| ("open", t));
        match (ack, open) {
            (Some(a), Some(o)) => Some(if o.1 < a.1 { o } else { a }),
            (a, o) => a.or(o),
        }
    }

    /// The first `open` that lets out every frame of epoch `e`.
    fn opened(&self, e: u64) -> Option<u64> {
        self.opens.iter().find(|o| o.covers(e)).map(|o| o.t)
    }

    /// Whether `p` was emitted before the queue held: a frame of epoch 1
    /// stamped strictly before the first `hold`, or, after an `open`, of
    /// the epoch filling at the `hold` that re-protects (TASK-0138),
    /// stamped before it. Only those: a first `hold` after the first cut
    /// must not excuse a later epoch's frames (planted late hold).
    pub fn unprotected(&self, p: &Paired) -> bool {
        self.holds.iter().any(|h| {
            let e = if h.after_open { h.filling } else { 1 };
            p.epoch == e && p.emit.t < h.t
        })
    }

    /// Whether every frame of epoch `e` should have left by the end.
    fn released(&self, e: u64) -> bool {
        self.opened(e).is_some()
            || self
                .epoch(e)
                .is_some_and(|x| x.ack.is_some() && x.release.is_some())
    }
}

/// The log as epochs; an inconsistent log is an error naming the line.
pub fn timeline(log: &GateLog) -> Result<Timeline, String> {
    let mut last_t = 0;
    let mut install = None;
    let (mut opens, mut holds) = (Vec::new(), Vec::new());
    // Open now (no hold since the last open); held since the last open.
    let (mut is_open, mut held) = (false, false);
    let mut epochs: Vec<Epoch> = Vec::new();
    let mut violations = Vec::new();
    let mut blocked = 0u64;
    // K: closed epochs that may wait for their release at once.
    let mut max_in_flight = 1u64;
    for (i, (no, ev)) in log.events.iter().enumerate() {
        let at = |m: String| format!("gate.log line {no}: {m}");
        if ev.t() < last_t {
            return Err(at(format!("stamp {} before the previous {last_t}", ev.t())));
        }
        last_t = ev.t();
        if is_open && !matches!(ev, GateEvent::Hold { .. }) {
            return Err(at("event after open".into()));
        }
        match *ev {
            GateEvent::Install { t } => {
                if i != 0 {
                    return Err(at("install is not the first event".into()));
                }
                install = Some(t);
            }
            _ if install.is_none() => return Err(at("event before install".into())),
            GateEvent::InFlight { k, .. } => {
                if i != 1 {
                    return Err(at("inflight is not right after install".into()));
                }
                if k == 0 {
                    return Err(at("inflight 0: at least one epoch is in flight".into()));
                }
                max_in_flight = k;
            }
            GateEvent::Open { t } => {
                // The open closes the filling epoch: the next cut's block
                // names the epoch after it.
                epochs.push(Epoch {
                    open: Some(t),
                    ..Epoch::default()
                });
                blocked = epochs.len() as u64;
                opens.push(Open {
                    t,
                    closed: blocked,
                    held_again: false,
                });
                is_open = true;
            }
            GateEvent::Hold { t } => {
                if held && !is_open {
                    return Err(at("hold given twice".into()));
                }
                if is_open && let Some(o) = opens.last_mut() {
                    o.held_again = true;
                }
                holds.push(Hold {
                    t,
                    filling: epochs.len() as u64 + 1,
                    after_open: is_open,
                });
                (is_open, held) = (false, true);
            }
            GateEvent::Epoch { t, mark, epoch } => {
                let what = format!("{} {epoch}", mark.as_str());
                if epoch == 0 || epoch > epochs.len() as u64 + 1 {
                    return Err(at(format!("{what}: epochs start at 1 and go up by one")));
                }
                if epoch == epochs.len() as u64 + 1 {
                    if mark != Mark::Stop && mark != Mark::Block {
                        return Err(at(format!("{what} before stop or block of epoch {epoch}")));
                    }
                    if let Some(prev) = epochs.last()
                        && prev.end().is_none()
                    {
                        return Err(at(format!(
                            "{what} while the guest of epoch {} never resumed (no cont)",
                            epoch - 1
                        )));
                    }
                    epochs.push(Epoch::default());
                }
                let ep = &mut epochs[(epoch - 1) as usize];
                let (stop, block, ack) = (ep.stop, ep.block, ep.ack);
                if ep.slot(mark).replace(t).is_some() {
                    return Err(at(format!("{what} given twice")));
                }
                match mark {
                    Mark::Stop => {}
                    Mark::Block => {
                        if epoch != blocked + 1 {
                            return Err(at(format!("{what}: blocks go up by one from 1")));
                        }
                        blocked = epoch;
                        if stop.is_none() {
                            violations.push(Reason {
                                code: Code::BlockWhileRunning,
                                detail: format!(
                                    "epoch {epoch}: block at {t} without the guest stopped"
                                ),
                            });
                        }
                        if let Some(old) = epoch.checked_sub(max_in_flight).filter(|&o| o > 0)
                            && epochs[(old - 1) as usize].release.is_none()
                            && !opens.iter().any(|o: &Open| o.covers(old))
                        {
                            violations.push(Reason {
                                code: Code::SecondBlockInFlight,
                                detail: format!(
                                    "epoch {epoch}: block at {t} while epoch {old} was not released"
                                ),
                            });
                        }
                    }
                    Mark::Cont if block.is_none() => {
                        violations.push(Reason {
                            code: Code::BlockWhileRunning,
                            detail: format!("epoch {epoch}: guest resumed at {t} before the block"),
                        });
                    }
                    Mark::Cont => {}
                    Mark::Ack | Mark::Release if block.is_none() => {
                        return Err(at(format!("{what} before block {epoch}")));
                    }
                    Mark::Ack => {}
                    Mark::Release => {
                        if ack.is_none() {
                            violations.push(Reason {
                                code: Code::ReleaseBeforeAck,
                                detail: format!(
                                    "epoch {epoch}: release at {t} without an ack before it"
                                ),
                            });
                        }
                    }
                }
            }
        }
    }
    let install = install.ok_or("gate.log: no install event")?;
    Ok(Timeline {
        install,
        opens,
        holds,
        epochs,
        violations,
    })
}

fn name(n: usize, f: &Frame) -> String {
    format!("frame {n} ({} {})", text::fmt_nonce(f.id), f.desc)
}

/// One emitted frame, its epoch and when it reached the switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    /// 1-based position among the emitted frames in time order.
    pub n: usize,
    pub epoch: u64,
    pub emit: Frame,
    pub switch_t: Option<u64>,
}

/// Frames at or after install, each side in time order; the k-th emission
/// of an id paired with its k-th arrival. Returns the pairs and the
/// switch frames nobody emitted. A frame arriving before its emission is
/// an error (clock or capture trouble), naming the frame.
pub fn pair(tl: &Timeline, frames: &Frames) -> Result<(Vec<Paired>, Vec<Frame>), String> {
    let sorted = |v: &[Frame]| {
        let mut v: Vec<Frame> = v.iter().filter(|f| f.t >= tl.install).cloned().collect();
        v.sort_by_key(|f| f.t);
        v
    };
    let (emit, switch) = (sorted(&frames.emit), sorted(&frames.switch));
    let mut arrivals: BTreeMap<u64, VecDeque<Frame>> = BTreeMap::new();
    for f in switch {
        arrivals.entry(f.id).or_default().push_back(f);
    }
    let mut out = Vec::with_capacity(emit.len());
    for (i, f) in emit.into_iter().enumerate() {
        let arrived = arrivals.get_mut(&f.id).and_then(VecDeque::pop_front);
        if let Some(s) = &arrived
            && s.t < f.t
        {
            return Err(format!(
                "{} reached the switch at {} before it was emitted",
                name(i + 1, &f),
                s.t
            ));
        }
        out.push(Paired {
            n: i + 1,
            epoch: tl.epoch_of(f.t),
            switch_t: arrived.map(|s| s.t),
            emit: f,
        });
    }
    let mut unknown: Vec<Frame> = arrivals.into_values().flatten().collect();
    unknown.sort_by_key(|f| f.t);
    Ok((out, unknown))
}

/// Judge one gate run. See the module doc for the epoch rule; FORMATS.md
/// lists every reason.
pub fn judge(log: &GateLog, frames: &Frames, acks: Option<&Acks>) -> GateVerdict {
    let tl = match timeline(log) {
        Ok(tl) => tl,
        Err(e) => return GateVerdict::invalid(e),
    };
    let (paired, unknown) = match pair(&tl, frames) {
        Ok(p) => p,
        Err(e) => return GateVerdict::invalid(e),
    };
    let mut v = GateVerdict {
        emitted: paired.len() as u64,
        committed: tl
            .epochs
            .iter()
            .filter(|e| e.ack.is_some() && e.release.is_some())
            .count() as u64,
        ..GateVerdict::default()
    };
    // Per epoch: (first offending frame, count).
    let mut early: BTreeMap<u64, (String, u64)> = BTreeMap::new();
    let mut missing: BTreeMap<u64, (String, u64)> = BTreeMap::new();
    let mut held_across = false;
    for p in &paired {
        let (e, f) = (p.epoch, &p.emit);
        if tl.unprotected(p) {
            // Left without a gate: nothing to judge but its arrival.
            v.at_switch += u64::from(p.switch_t.is_some());
            continue;
        }
        match p.switch_t {
            Some(st) => {
                v.at_switch += 1;
                let bound = tl.may_leave_after(e, acks);
                match bound {
                    Some((what, b)) if st > b => {
                        held_across |= what != "open";
                    }
                    _ => {
                        let after = match bound {
                            Some((what, b)) => format!("{what} at {b}"),
                            None => "never acked, gate never opened".into(),
                        };
                        let first = format!(
                            "epoch {e}: {} reached the switch at {}, {after}",
                            name(p.n, f),
                            st
                        );
                        early.entry(e).or_insert((first, 0)).1 += 1;
                    }
                }
            }
            None if tl.released(e) => {
                let first = format!("epoch {e}: {} never reached the switch", name(p.n, f));
                missing.entry(e).or_insert((first, 0)).1 += 1;
            }
            None => v.held += 1,
        }
    }
    v.reasons = tl.violations;
    for (code, per_epoch) in [(Code::EarlyFrame, early), (Code::MissingFrame, missing)] {
        for (e, (first, n)) in per_epoch {
            v.reasons.push(Reason {
                code,
                detail: format!("{first}; {n} frame(s) of epoch {e}"),
            });
        }
    }
    if let Some(f) = unknown.first() {
        v.reasons.push(Reason {
            code: Code::UnknownFrame,
            detail: format!(
                "switch frame at {} ({} {}) was never emitted; {} such frame(s)",
                f.t,
                text::fmt_nonce(f.id),
                f.desc,
                unknown.len()
            ),
        });
    }
    if v.reasons.is_empty() && !held_across {
        v.reasons.push(Reason {
            code: Code::Vacuous,
            detail:
                "no frame of a committed epoch reached the switch: the run cannot show the gate"
                    .into(),
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(events: &str) -> GateLog {
        let text = format!("{}{events}", log_header("primary", 1000));
        GateLog::parse(&text, "gate.log").unwrap()
    }

    fn frames(lines: &str) -> Frames {
        Frames::parse(
            &format!("{FRAMES_MAGIC} 1\nclock realtime\n{lines}"),
            "frames",
        )
        .unwrap()
    }

    const HONEST: &str = "10 install\n20 stop 1\n21 block 1\n22 cont 1\n30 ack 1\n31 release 1\n40 stop 2\n41 block 2\n50 ack 2\n51 release 2\n60 open\n";

    #[test]
    fn honest_run_passes() {
        let f = frames(
            "15 emit 0000000000000001 a\n25 emit 0000000000000002 b\n35 switch 0000000000000001 a\n52 switch 0000000000000002 b\n",
        );
        let v = judge(&log(HONEST), &f, None);
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
        assert_eq!((v.committed, v.emitted, v.at_switch, v.held), (2, 2, 2, 0));
    }

    fn acks(lines: &str) -> Acks {
        Acks::parse(&format!("{ACKS_MAGIC} 1\nclock realtime\n{lines}"), "acks").unwrap()
    }

    #[test]
    fn the_standby_acks_decide_when_given() {
        let f = frames(
            "15 emit 0000000000000001 a\n25 emit 0000000000000002 b\n35 switch 0000000000000001 a\n52 switch 0000000000000002 b\n",
        );
        let v = judge(&log(HONEST), &f, Some(&acks("29 ack 1\n49 ack 2\n")));
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
        // The log claims ack 1 at 30; the standby sent it at 36: frame 1
        // left before the standby held its epoch.
        let v = judge(&log(HONEST), &f, Some(&acks("36 ack 1\n49 ack 2\n")));
        assert_eq!(v.codes(), ["early-frame"], "{}", v.render());
        assert!(
            v.reasons[0].detail.contains("standby ack at 36"),
            "{}",
            v.render()
        );
        // No standby ack for epoch 2 at all: only the opening at 60 counts.
        let v = judge(&log(HONEST), &f, Some(&acks("29 ack 1\n")));
        assert_eq!(v.codes(), ["early-frame"], "{}", v.render());
        assert!(v.reasons[0].detail.contains("epoch 2"), "{}", v.render());
    }

    #[test]
    fn acks_must_go_forward() {
        let p = |l: &str| Acks::parse(&format!("{ACKS_MAGIC} 1\nclock realtime\n{l}"), "acks");
        assert!(p("5 ack 2\n4 ack 3\n").is_err());
        assert!(p("5 ack 2\n6 ack 2\n").is_err());
        assert!(p("5 ack x\n").is_err());
        assert_eq!(p("5 ack 1\n5 ack 2\n").unwrap().at.len(), 2);
        assert_eq!(
            Acks::render(&[(1, 5), (2, 7)]),
            format!("{ACKS_MAGIC} 1\nclock realtime\n5 ack 1\n7 ack 2\n")
        );
    }

    /// TASK-0138: unprotected (epoch 2 never acked, epoch 3 closed by the
    /// open, both let out by it), then held again for a new standby from
    /// epoch 4 on.
    const REPROTECTED: &str = "10 install\n12 hold\n20 stop 1\n21 block 1\n22 cont 1\n30 ack 1\n31 release 1\n40 stop 2\n41 block 2\n42 cont 2\n60 open\n70 hold\n80 stop 4\n81 block 4\n82 cont 4\n90 ack 4\n91 release 4\n";

    #[test]
    fn a_reprotected_queue_holds_again_after_its_hold() {
        // a: epoch 1 after its ack; b: epoch 2 at the open; c: epoch 4
        // while open, before the re-hold (passes, excused); d: epoch 4
        // after the re-hold, after its ack; e: epoch 5, still held.
        let honest = "15 emit 0000000000000001 a\n35 switch 0000000000000001 a\n45 emit 0000000000000002 b\n61 switch 0000000000000002 b\n65 emit 0000000000000003 c\n66 switch 0000000000000003 c\n75 emit 0000000000000004 d\n92 switch 0000000000000004 d\n85 emit 0000000000000005 e\n";
        let v = judge(&log(REPROTECTED), &frames(honest), None);
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
        assert_eq!(
            (v.emitted, v.at_switch, v.held),
            (5, 4, 1),
            "{}",
            v.render()
        );
        // d leaves before ack 4: the re-hold excuses only what came before it.
        let early = honest.replace(
            "92 switch 0000000000000004 d",
            "76 switch 0000000000000004 d",
        );
        let v = judge(&log(REPROTECTED), &frames(&early), None);
        assert_eq!(v.codes(), ["early-frame"], "{}", v.render());
        assert!(
            v.reasons[0].detail.starts_with("epoch 4: frame 4 "),
            "{}",
            v.render()
        );
        // The new standby never acks its seed (epoch 4): the open does not
        // let out what the re-hold holds. d leaving is early; d held is
        // held, not missing.
        let unacked = REPROTECTED.replace("90 ack 4\n91 release 4\n", "");
        let v = judge(&log(&unacked), &frames(&early), None);
        assert_eq!(v.codes(), ["early-frame"], "{}", v.render());
        let held = honest.replace("92 switch 0000000000000004 d\n", "");
        let v = judge(&log(&unacked), &frames(&held), None);
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
        assert_eq!(v.held, 2, "{}", v.render());
        // A second hold without an open is still an error.
        let twice = REPROTECTED.replace("60 open\n", "");
        assert!(timeline(&log(&twice)).is_err());
    }

    #[test]
    fn a_reprotected_cut_of_the_epoch_the_open_closed_is_refused() {
        // The old mode switch (x-plant-same-epoch): the open did not close
        // epoch 3, and the re-protected session's first cut names it.
        let same = REPROTECTED.replace(" 4\n", " 3\n");
        let e = timeline(&log(&same)).err().unwrap_or_default();
        assert!(e.contains("block 3: blocks go up by one"), "{e}");
    }

    #[test]
    fn frame_at_the_ack_instant_is_early() {
        let f = frames("15 emit 0000000000000001 a\n30 switch 0000000000000001 a\n");
        let v = judge(&log(HONEST), &f, None);
        assert_eq!(v.codes(), ["early-frame"]);
        assert!(
            v.reasons[0].detail.contains(
                "epoch 1: frame 1 (0000000000000001 a) reached the switch at 30, ack at 30"
            ),
            "{}",
            v.render()
        );
    }

    #[test]
    fn frame_at_the_cont_instant_belongs_to_the_closing_epoch() {
        let tl = timeline(&log(HONEST)).unwrap();
        assert_eq!(tl.epoch_of(22), 1);
        assert_eq!(tl.epoch_of(23), 2);
        assert_eq!(tl.epoch_of(99), 3);
    }

    #[test]
    fn identical_frames_pair_in_order() {
        let f = frames(
            "15 emit 0000000000000001 a\n25 emit 0000000000000001 a\n35 switch 0000000000000001 a\n36 switch 0000000000000001 a\n",
        );
        // The second emission is epoch 2 (after cont 1) but arrived at 36,
        // before ack 2 at 50.
        let v = judge(&log(HONEST), &f, None);
        assert_eq!(v.codes(), ["early-frame"]);
        assert!(
            v.reasons[0].detail.starts_with("epoch 2: frame 2 "),
            "{}",
            v.render()
        );
    }

    #[test]
    fn missing_held_unknown() {
        let no_open = HONEST.replace("60 open\n", "");
        let f = frames(
            "15 emit 0000000000000001 a\n45 emit 0000000000000002 b\n55 emit 0000000000000003 c\n35 switch 0000000000000009 z\n",
        );
        let v = judge(&log(&no_open), &f, None);
        // a: epoch 1, released, absent -> missing. b, c: epoch 2 (cont 1
        // at 22, no cont 2), released, absent -> missing.
        assert_eq!(
            v.codes(),
            ["missing-frame", "unknown-frame"],
            "{}",
            v.render()
        );
        // Epoch 2 without ack: held, not missing.
        let unacked = "10 install\n20 stop 1\n21 block 1\n22 cont 1\n30 ack 1\n31 release 1\n40 stop 2\n41 block 2\n";
        let f = frames(
            "15 emit 0000000000000001 a\n45 emit 0000000000000002 b\n35 switch 0000000000000001 a\n",
        );
        let v = judge(&log(unacked), &f, None);
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
        assert_eq!(v.held, 1);
    }

    #[test]
    fn protocol_violations() {
        let early = "10 install\n20 stop 1\n21 block 1\n22 cont 1\n23 release 1\n30 ack 1\n";
        let f = frames("15 emit 0000000000000001 a\n24 switch 0000000000000001 a\n");
        let v = judge(&log(early), &f, None);
        assert_eq!(
            v.codes(),
            ["release-before-ack", "early-frame"],
            "{}",
            v.render()
        );

        let second = "10 install\n20 stop 1\n21 block 1\n22 cont 1\n25 stop 2\n26 block 2\n27 cont 2\n30 ack 1\n31 release 1\n";
        let v = judge(
            &log(second),
            &frames("15 emit 0000000000000001 a\n32 switch 0000000000000001 a\n"),
            None,
        );
        assert_eq!(v.codes(), ["second-block-in-flight"], "{}", v.render());

        let running = "10 install\n21 block 1\n22 stop 1\n23 cont 1\n30 ack 1\n31 release 1\n";
        let v = judge(
            &log(running),
            &frames("15 emit 0000000000000001 a\n32 switch 0000000000000001 a\n"),
            None,
        );
        assert_eq!(v.codes(), ["block-while-running"], "{}", v.render());
    }

    #[test]
    fn inconsistent_logs_are_invalid() {
        for (events, want) in [
            ("20 stop 1\n", "before install"),
            ("10 install\n9 stop 1\n", "before the previous"),
            ("10 install\n20 stop 2\n", "epochs start at 1"),
            ("10 install\n20 stop 1\n21 stop 1\n", "given twice"),
            ("10 install\n20 stop 1\n21 ack 1\n", "before block 1"),
            (
                "10 install\n20 stop 1\n21 block 1\n22 stop 2\n",
                "never resumed",
            ),
            ("10 install\n20 open\n21 stop 1\n", "after open"),
        ] {
            let v = judge(&log(events), &Frames::default(), None);
            assert_eq!(v.codes(), ["bad-evidence"], "{events}");
            assert!(
                v.reasons[0].detail.contains(want),
                "{events}: {}",
                v.render()
            );
        }
        assert_eq!(
            judge(&log(HONEST), &Frames::default(), None).codes(),
            ["vacuous"]
        );
    }

    #[test]
    fn render_round_trips_frames() {
        let f = frames(
            "15 emit 0000000000000001 arp who-has x\n35 switch 0000000000000001 arp who-has x\n",
        );
        assert_eq!(Frames::parse(&f.render(), "frames").unwrap(), f);
    }

    #[test]
    fn frame_id_is_fnv1a() {
        assert_eq!(frame_id(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(frame_id(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
