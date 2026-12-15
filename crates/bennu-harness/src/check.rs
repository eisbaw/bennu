//! The survival checker: a pure function from run evidence to a verdict
//! (TESTING.md "Verdicts"; rules in acceptance/FORMATS.md, "Checker rules").
//!
//! Order: consistency of the client and rig logs first (a log that breaks
//! one is reported alone: nothing else in it can be trusted), then the
//! preconditions; if any fails the verdict is INVALID and FAIL rules are not
//! evaluated, because a run that proves nothing cannot show a system bug
//! either. Within a class every violated rule is reported, not just the
//! first.
//!
//! "The kill" is the authority change: the kill or the fence of the
//! primary. What the capture says about the time after it comes from the
//! rig log 2 summaries or from the guest frames of a rig log 3 run
//! ([`Capture`]); the rules read only that view.

use std::collections::{BTreeMap, BTreeSet};

use bennu_wire::{RecordSummary, TxnId};

use crate::client_log::{ClientLog, EndReason};
use crate::guest_frames::{self, FrameKind, GuestFrames};
use crate::manifest::{self, Manifest};
use crate::query::{QueryOutcome, QueryResult};
use crate::rig_log::{Authority, AuthorityKind, RigEvent, RigLog};
use crate::text::fmt_nonce;
use crate::verdict::{Code, Reason, Verdict};

pub struct Evidence<'a> {
    pub client: &'a ClientLog,
    pub manifest: &'a Manifest,
    pub rig: &'a RigLog,
    /// Absent when the rig had no node to query.
    pub query: Option<&'a QueryResult>,
    /// The guest frames of a rig log 3 run; `None` with a rig log 2, whose
    /// capture summaries are in the log itself.
    pub frames: Option<&'a GuestFrames>,
}

/// Acks are (t, seq, checksum). An ack stamped exactly at the kill counts
/// as before it: it cannot be a reply from the node that took over.
type Ack = (u64, u64, u32);

/// What the capture shows at and after the kill (a frame at the kill
/// instant counts as after it), from either evidence version.
struct Capture<'a> {
    /// Frames each node's links carried into the switch, delivered or
    /// not. A node without an entry has no capture evidence.
    captured: BTreeMap<&'a str, u64>,
    /// Of those, frames not cut by the rig log's cut windows. Version 2
    /// has no cut windows: every captured frame counts.
    delivered: BTreeMap<&'a str, u64>,
    /// The first (version 3: delivered) reply to the client: node, time.
    first_reply: Option<(&'a str, u64)>,
    /// Some reply frame was captured, delivered or not.
    reply_captured: bool,
}

impl<'a> Capture<'a> {
    fn from_summaries(rig: &'a RigLog) -> Self {
        let mut captured = BTreeMap::new();
        let mut first_reply = None;
        for e in &rig.events {
            match e {
                RigEvent::EmittedAfterKill { node, count, .. } => {
                    captured.insert(node.as_str(), *count);
                }
                RigEvent::FirstReplyAfterKill { node, frame_t, .. } => {
                    first_reply = Some((node.as_str(), *frame_t));
                }
                _ => {}
            }
        }
        Capture {
            delivered: captured.clone(),
            captured,
            first_reply,
            reply_captured: first_reply.is_some(),
        }
    }

    fn from_frames(frames: &'a GuestFrames, rig: &RigLog, kill_t: u64) -> Self {
        let mut c = Capture {
            captured: frames
                .captured
                .iter()
                .map(|(_, n)| (n.as_str(), 0))
                .collect(),
            delivered: BTreeMap::new(),
            first_reply: None,
            reply_captured: false,
        };
        for f in frames.frames.iter().filter(|f| f.t >= kill_t) {
            let node = frames.node_of(&f.link);
            *c.captured.entry(node).or_default() += 1;
            let reply = f.kind == FrameKind::Reply;
            c.reply_captured |= reply;
            if rig.cut_at(&f.link, f.t) {
                continue;
            }
            *c.delivered.entry(node).or_default() += 1;
            if reply && c.first_reply.is_none() {
                c.first_reply = Some((node, f.t));
            }
        }
        c
    }

    fn delivered(&self, node: &str) -> u64 {
        self.delivered.get(node).copied().unwrap_or(0)
    }
}

/// Delivered guest frames of the whole run as (t, node), in time order.
fn delivered_frames<'a>(
    frames: &'a GuestFrames,
    rig: &'a RigLog,
) -> impl Iterator<Item = (u64, &'a str)> + 'a {
    frames
        .frames
        .iter()
        .filter(|f| !rig.cut_at(&f.link, f.t))
        .map(|f| (f.t, frames.node_of(&f.link)))
}

/// Per node, guest frames captured at or after the kill that were not
/// delivered: what a fenced or cut node tried to send. Information only,
/// never part of the verdict; empty without guest frames or a kill.
pub fn undelivered_after_kill(ev: &Evidence) -> Vec<(String, u64)> {
    let (Some(frames), Some(auth)) = (ev.frames, reference(ev)) else {
        return vec![];
    };
    let c = Capture::from_frames(frames, ev.rig, auth.t);
    c.captured
        .iter()
        .map(|(n, k)| (n.to_string(), k - c.delivered(n)))
        .filter(|(_, k)| *k > 0)
        .collect()
}

pub fn check(ev: &Evidence) -> Verdict {
    let primary = ev.manifest.primary.as_str();
    let acks: Vec<Ack> = ev.client.acks().collect();
    let authority = reference(ev);
    let kill_t = authority.map(|a| a.t);
    let acks_before_kill = kill_t.map_or(0, |k| acks.iter().filter(|a| a.0 <= k).count() as u64);
    // Time of the first ack after the kill (the reply the failover owes).
    let first_ack_after = kill_t.and_then(|k| acks.iter().find(|a| a.0 > k).map(|a| a.0));
    let first_ack_after_kill = first_ack_after.zip(kill_t).map(|(a, k)| a - k);
    let verdict = |reasons| {
        Verdict::new(
            reasons,
            acks.len() as u64,
            acks_before_kill,
            first_ack_after_kill,
        )
    };

    let inconsistent: Vec<Reason> = [
        ev.client
            .first_violation()
            .map(|v| Reason::new(Code::ClientLogInconsistent, v.to_string())),
        ev.rig
            .first_violation(primary)
            .map(|v| Reason::new(Code::RigLogInconsistent, v.to_string())),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !inconsistent.is_empty() {
        return verdict(inconsistent);
    }

    let promoted: Vec<&str> = ev
        .rig
        .events
        .iter()
        .filter_map(|e| match e {
            RigEvent::Promoted { node, .. } => Some(node.as_str()),
            _ => None,
        })
        .collect();
    let capture = kill_t.map(|k| match ev.frames {
        Some(f) => Capture::from_frames(f, ev.rig, k),
        None => Capture::from_summaries(ev.rig),
    });

    let invalid = preconditions(
        ev,
        authority,
        &acks,
        acks_before_kill,
        first_ack_after,
        &promoted,
        capture.as_ref(),
    );
    if !invalid.is_empty() {
        return verdict(invalid);
    }
    let authority = authority.expect("preconditions guarantee a kill");
    let capture = capture.expect("preconditions guarantee a kill");
    verdict(rules(ev, authority, &acks, &promoted, &capture))
}

/// "The kill": the kill or fence of the primary; in a kept run (no such
/// line, and the manifest declares `expect promoted none`) the triggered
/// fault, the instant the run is judged from while the primary keeps
/// authority.
fn reference(ev: &Evidence) -> Option<Authority> {
    let declared_none = ev
        .manifest
        .expect
        .as_ref()
        .is_some_and(|e| e.promoted.is_none());
    ev.rig.authority_change(&ev.manifest.primary).or_else(|| {
        ev.rig
            .trigger()
            .filter(|_| declared_none)
            .map(|(t, _)| Authority {
                t,
                kind: AuthorityKind::Kept,
            })
    })
}

/// The node whose records are judged and that must carry the first reply
/// after the kill, and the word naming its role in details.
fn judged<'a>(ev: &'a Evidence, promoted: &[&'a str]) -> Option<(&'a str, &'static str)> {
    match &ev.manifest.expect {
        Some(e) => e.serving.as_deref().map(|n| (n, "serving")),
        None => match promoted {
            [node] => Some((*node, "promoted")),
            _ => None,
        },
    }
}

fn preconditions(
    ev: &Evidence,
    authority: Option<Authority>,
    acks: &[Ack],
    acks_before_kill: u64,
    first_ack_after: Option<u64>,
    promoted: &[&str],
    capture: Option<&Capture>,
) -> Vec<Reason> {
    let ack_after_kill = first_ack_after.is_some();
    let m = ev.manifest;
    let primary = m.primary.as_str();
    let mut r = Vec::new();

    if ev.client.header.nonce != m.nonce {
        r.push(Reason::new(
            Code::NonceMismatch,
            format!(
                "client {} manifest {}",
                fmt_nonce(ev.client.header.nonce),
                fmt_nonce(m.nonce)
            ),
        ));
    }
    for node in promoted {
        if !m.standbys.iter().any(|s| s == node) {
            r.push(Reason::new(
                Code::BadEvidence,
                format!("promoted node '{node}' is not a standby in the manifest"),
            ));
        }
    }
    if let Some(f) = ev.frames {
        let declared: BTreeSet<&str> = m.nodes().collect();
        for (link, node) in f
            .captured
            .iter()
            .filter(|(_, n)| !declared.contains(n.as_str()))
        {
            r.push(Reason::new(
                Code::BadEvidence,
                format!(
                    "guest-frames: captured link {link} names node '{node}', not in the manifest"
                ),
            ));
        }
    }
    let end = ev.client.end();
    match end {
        None => r.push(Reason::new(
            Code::ClientLogIncomplete,
            "no 'end' line: the client did not finish",
        )),
        Some((_, EndReason::ConnectFailed, d)) => r.push(Reason::new(Code::ClientConnectFailed, d)),
        Some(_) => {}
    }

    let (Some(auth), Some(capture)) = (authority, capture) else {
        r.push(Reason::new(
            Code::NoKill,
            format!("no 'kill {primary}' in the rig log"),
        ));
        return r;
    };
    let kill_t = auth.t;
    r.extend(trigger_mismatch(ev, auth, acks));
    if let Some(name) = &m.crash_point
        && !crash_point_noted(ev.rig, name, kill_t)
    {
        r.push(Reason::new(Code::CrashPointNotReached, name.clone()));
    }
    if auth.kind == AuthorityKind::Kill {
        let dead = ev
            .rig
            .events
            .iter()
            .any(|e| matches!(e, RigEvent::Dead { node, .. } if node == primary));
        if !dead {
            r.push(Reason::new(
                Code::KillIncomplete,
                format!("no 'dead {primary}' in the rig log"),
            ));
        }
        for link in m.links_of(primary) {
            if !link_ends_down(ev.rig, link) {
                r.push(Reason::new(
                    Code::KillIncomplete,
                    format!("link {link} not down at the end of the rig log"),
                ));
            }
        }
    }
    if acks_before_kill < m.min_acks_before_kill {
        r.push(Reason::new(
            Code::TooFewAcksBeforeKill,
            format!(
                "{acks_before_kill} acknowledged before the kill, need {}",
                m.min_acks_before_kill
            ),
        ));
    }
    if matches!(end, Some((_, EndReason::Done, _))) && !ack_after_kill {
        r.push(Reason::new(
            Code::ClientIdleAfterKill,
            "client finished without a transaction after the kill",
        ));
    }
    if m.expect.is_some() && ev.frames.is_none() {
        r.push(Reason::new(
            Code::NoCaptureEvidence,
            "the manifest declares an outcome, which needs guest frames (rig log 3)",
        ));
    }
    if m.expect.as_ref().is_some_and(|e| e.protected.is_some()) && leases(ev.rig).len() < 2 {
        r.push(Reason::new(
            Code::NoCaptureEvidence,
            "the manifest declares protected, which needs the witness's lease at the start and the end (two lease lines)",
        ));
    }
    for node in m.nodes() {
        match capture.captured.get(node) {
            None if ev.frames.is_some() => r.push(Reason::new(
                Code::NoCaptureEvidence,
                format!("no captured link of {node} in guest-frames"),
            )),
            None => r.push(Reason::new(
                Code::NoCaptureEvidence,
                format!("no 'emitted-after-kill {node}' in the rig log"),
            )),
            // A killed primary is silent, whether or not its cut links
            // dropped what it sent: the kill did not take.
            Some(&n) if node == primary && n > 0 && auth.kind == AuthorityKind::Kill => {
                r.push(Reason::new(
                    Code::PrimaryEmittedAfterKill,
                    format!("{n} frames from {primary} after the kill"),
                ))
            }
            Some(_) => {}
        }
    }
    if let Some(ack_t) = first_ack_after {
        if !capture.reply_captured {
            let missing = if ev.frames.is_some() {
                "guest-frames has no reply frame at or after it"
            } else {
                "the rig log has no 'first-reply-after-kill'"
            };
            r.push(Reason::new(
                Code::NoCaptureEvidence,
                format!("client got a reply after the kill but {missing}"),
            ));
        }
        // The client cannot receive a reply before the switch carried it: an
        // earlier ack is a reply the capture did not attribute, e.g. one the
        // primary sent before it died.
        if let Some((_, frame_t)) = capture.first_reply.filter(|f| ack_t < f.1) {
            r.push(Reason::new(
                Code::AckBeforeReplyFrame,
                format!("first ack after the kill at {ack_t}, first reply frame at {frame_t}"),
            ));
        }
    }
    if let Some(q) = ev.query {
        r.extend(duplicate_records(q));
    }
    if let Some((node, role)) = judged(ev, promoted) {
        match ev.query {
            None => r.push(Reason::new(
                Code::NoQueryEvidence,
                if role == "promoted" {
                    format!("node {node} was promoted but not queried")
                } else {
                    format!("serving node {node} was not queried")
                },
            )),
            Some(q) => {
                if q.node != node {
                    r.push(Reason::new(
                        Code::QueryWrongNode,
                        format!("queried {}, {role} {node}", q.node),
                    ));
                }
                let end_t = end.map_or(0, |e| e.0);
                if q.start <= end_t || q.start <= kill_t {
                    r.push(Reason::new(
                        Code::QueryTooEarly,
                        format!(
                            "query started at {}, client ended at {end_t}, kill at {kill_t}",
                            q.start
                        ),
                    ));
                }
                r.extend(capture_too_early(ev, q));
            }
        }
    }
    r
}

/// `kill-trigger-mismatch`: the fault (the kill, or in a fence run the
/// triggered link-down or freeze at or before the fence) was triggered
/// by ack K.
fn trigger_mismatch(ev: &Evidence, auth: Authority, acks: &[Ack]) -> Option<Reason> {
    let primary = ev.manifest.primary.as_str();
    let k = ev.manifest.min_acks_before_kill;
    let mismatch = |d: String| Some(Reason::new(Code::KillTriggerMismatch, d));
    let (fault_t, seq, what, verb, noun) = match auth.kind {
        AuthorityKind::Kill => match ev.rig.kill_of(primary) {
            Some((t, Some(seq))) => (t, seq, "kill", "kills", "kill"),
            _ => return mismatch(format!("'kill {primary}' has no after-ack trigger")),
        },
        // A kept run is judged from its trigger, so it has one.
        AuthorityKind::Kept => match ev.rig.trigger() {
            Some((t, seq)) => (t, seq, "fault", "acts", "fault"),
            None => return mismatch("a kept run without an after-ack trigger".into()),
        },
        AuthorityKind::Fence => match ev.rig.triggered_fault().filter(|c| c.0 <= auth.t) {
            Some((t, seq)) => (t, seq, "fault", "acts", "fault"),
            None => {
                return mismatch(format!(
                    "'fence {primary}' has no link-down or freeze with an after-ack trigger at or \
                     before it"
                ));
            }
        },
    };
    if seq != k {
        return mismatch(format!(
            "{what} after-ack {seq}, but the rig {verb} on ack {k} (min-acks-before-kill)"
        ));
    }
    if !acks.iter().any(|a| a.1 == seq && a.0 <= fault_t) {
        return mismatch(format!(
            "{what} after-ack {seq}, but the client log has no ack {seq} by the {noun}"
        ));
    }
    None
}

/// `capture-too-early`: the capture must cover the query.
fn capture_too_early(ev: &Evidence, q: &QueryResult) -> Vec<Reason> {
    let early = |d: String| Reason::new(Code::CaptureTooEarly, d);
    if let Some(f) = ev.frames {
        return if f.until < q.done {
            vec![early(format!(
                "guest-frames until {} is before the query was done at {}",
                f.until, q.done
            ))]
        } else {
            vec![]
        };
    }
    ev.rig
        .events
        .iter()
        .filter(|e| {
            matches!(
                e,
                RigEvent::EmittedAfterKill { .. } | RigEvent::FirstReplyAfterKill { .. }
            ) && e.t() < q.done
        })
        .map(|e| {
            early(format!(
                "'{}' before the query was done at {}",
                e.line().trim_end(),
                q.done
            ))
        })
        .collect()
}

/// A `note crash-point <name> epoch <E>` stamped at or before the kill: the
/// kill landed while the point was held.
fn crash_point_noted(rig: &RigLog, name: &str, kill_t: u64) -> bool {
    rig.events.iter().any(|e| match e {
        RigEvent::Note { t, text } if *t <= kill_t => matches!(
            text.split(' ').collect::<Vec<_>>()[..],
            ["crash-point", n, "epoch", epoch] if n == name && epoch.parse::<u64>().is_ok()
        ),
        _ => false,
    })
}

/// The link's last event is link-down. The rig cuts links just before the
/// SIGKILL, so the order relative to the kill is not checked.
/// The witness's leases the rig logged, in order: (term, holder).
fn leases(rig: &RigLog) -> Vec<(u64, &str)> {
    rig.events
        .iter()
        .filter_map(|e| match e {
            RigEvent::Lease { term, holder, .. } => Some((*term, holder.as_str())),
            _ => None,
        })
        .collect()
}

fn link_ends_down(rig: &RigLog, link: &str) -> bool {
    let last = rig.events.iter().fold(None, |state, e| match e {
        RigEvent::LinkDown { link: l, .. } if l == link => Some(false),
        RigEvent::LinkUp { link: l, .. } if l == link => Some(true),
        _ => state,
    });
    last == Some(false)
}

/// Checksums the query reported per ID, in a stable order.
fn held_by_id(records: &[RecordSummary]) -> BTreeMap<TxnId, Vec<u32>> {
    let mut held: BTreeMap<TxnId, Vec<u32>> = BTreeMap::new();
    for s in records {
        held.entry(s.id).or_default().push(s.checksum);
    }
    held
}

/// IDs reported more than once with one checksum: an honest server stores
/// an ID once, so the query file is not trustworthy evidence. (Differing
/// checksums are a FAIL, see [`rules`].)
fn duplicate_records(q: &QueryResult) -> Vec<Reason> {
    let QueryOutcome::Records(records) = &q.outcome else {
        return vec![];
    };
    held_by_id(records)
        .into_iter()
        .filter(|(_, cs)| cs.len() > 1 && cs.iter().all(|c| *c == cs[0]))
        .map(|(id, cs)| {
            Reason::new(
                Code::BadEvidence,
                format!(
                    "query reports {id} {} times with checksum {:08x}",
                    cs.len(),
                    cs[0]
                ),
            )
        })
        .collect()
}

/// FAIL for an ID the node holds more than once. Checksums are listed
/// sorted, so the reason does not depend on the order the server reported.
fn conflicting(id: TxnId, checksums: &[u32], node: &str) -> Reason {
    let mut cs = checksums.to_vec();
    cs.sort_unstable();
    let cs: Vec<String> = cs.iter().map(|c| format!("{c:08x}")).collect();
    Reason::new(
        Code::ChecksumMismatch,
        format!(
            "{id} held {} times by {node}, checksums {}",
            checksums.len(),
            cs.join(" ")
        ),
    )
}

/// `promoted-before-kill`: a promotion the rig observed (never a rig
/// promotion, which the log rules handle) seen before the kill.
fn promoted_before_kill(rig: &RigLog, auth: Authority) -> Vec<Reason> {
    rig.events
        .iter()
        .filter_map(|e| match e {
            RigEvent::Promoted {
                node,
                seen: Some((how, seen_t)),
                ..
            } if *seen_t < auth.t => Some(Reason::new(
                Code::PromotedBeforeKill,
                format!(
                    "{node} {} at {seen_t}, {} at {}",
                    how.as_str(),
                    auth.kind.as_str(),
                    auth.t
                ),
            )),
            _ => None,
        })
        .collect()
}

fn rules(
    ev: &Evidence,
    auth: Authority,
    acks: &[Ack],
    promoted: &[&str],
    capture: &Capture,
) -> Vec<Reason> {
    let mut r = Vec::new();
    let (_, end, detail) = ev
        .client
        .end()
        .expect("preconditions guarantee an end line");
    let end_code = match end {
        EndReason::Done | EndReason::ConnectFailed => None,
        EndReason::Reset => Some(Code::ConnectionReset),
        EndReason::Closed => Some(Code::ConnectionClosed),
        EndReason::Timeout => Some(Code::ReplyTimeout),
        EndReason::Protocol => Some(Code::ProtocolError),
        EndReason::Io => Some(Code::ConnectionError),
    };
    if let Some(code) = end_code {
        r.push(Reason::new(code, detail));
    }
    r.extend(promoted_before_kill(ev.rig, auth));
    if let Some(e) = ev
        .frames
        .and_then(|f| guest_frames::two_emitters(delivered_frames(f, ev.rig)))
    {
        r.push(Reason::new(
            Code::TwoEmitters,
            format!("{} {} {} {} {}", e.a, e.b, e.a_t1, e.b_t, e.a_t2),
        ));
    }
    match &ev.manifest.expect {
        Some(expect) => {
            let mut observed: Vec<String> = promoted.iter().map(|s| s.to_string()).collect();
            observed.sort();
            let wanted: Vec<String> = expect.promoted.iter().cloned().collect();
            if observed != wanted {
                r.push(Reason::new(
                    Code::OutcomeMismatch,
                    format!(
                        "promoted expected {} observed {}",
                        manifest::list_or_none(&wanted),
                        manifest::list_or_none(&observed)
                    ),
                ));
            }
            let emitters: Vec<String> = ev
                .manifest
                .nodes()
                .filter(|n| capture.delivered(n) > 0)
                .map(str::to_string)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if emitters != expect.emitters {
                r.push(Reason::new(
                    Code::OutcomeMismatch,
                    format!(
                        "emitters expected {} observed {}",
                        manifest::list_or_none(&expect.emitters),
                        manifest::list_or_none(&emitters)
                    ),
                ));
            }
            if let Some(want) = expect.protected {
                // Protection survived: no term change at the witness.
                let l = leases(ev.rig);
                let observed = l.first().map(|f| f.0) == l.last().map(|e| e.0);
                if observed != want {
                    let yn = |b: bool| if b { "yes" } else { "no" };
                    r.push(Reason::new(
                        Code::OutcomeMismatch,
                        format!("protected expected {} observed {}", yn(want), yn(observed)),
                    ));
                }
            }
        }
        None => {
            let node = match promoted {
                [] => {
                    r.push(Reason::new(Code::NoPromotedNode, ""));
                    None
                }
                [node] => Some(*node),
                many => {
                    r.push(Reason::new(Code::MultiplePromotedNodes, many.join(" ")));
                    return r;
                }
            };
            // Single authority: after the kill only the promoted node may emit.
            for standby in &ev.manifest.standbys {
                let n = capture.delivered(standby);
                if Some(standby.as_str()) != node && n > 0 {
                    r.push(Reason::new(
                        Code::UnpromotedNodeEmitted,
                        format!("{standby} emitted {n} frames after the kill"),
                    ));
                }
            }
        }
    }
    let Some((node, role)) = judged(ev, promoted) else {
        return r;
    };
    let query = ev
        .query
        .expect("preconditions guarantee a query of the judged node");
    match &query.outcome {
        QueryOutcome::Error(e) => r.push(Reason::new(Code::QueryFailed, e.as_str())),
        QueryOutcome::Records(records) => {
            // Records of any other nonce are ignored: leftovers of an earlier
            // run must not count as present.
            let mut held = held_by_id(records);
            for &(_, seq, acked) in acks {
                let id = TxnId {
                    nonce: ev.manifest.nonce,
                    seq,
                };
                match held.remove(&id).as_deref() {
                    None => r.push(Reason::new(Code::MissingId, id.to_string())),
                    Some([c]) if *c == acked => {}
                    Some([c]) => r.push(Reason::new(
                        Code::ChecksumMismatch,
                        format!("{id} acknowledged {acked:08x}, {node} holds {c:08x}"),
                    )),
                    Some(cs) => r.push(conflicting(id, cs, node)),
                }
            }
            // Two versions of one record, acknowledged or not, whatever
            // their order: the node does not hold a consistent store.
            for (id, cs) in held {
                if cs.iter().any(|c| *c != cs[0]) {
                    r.push(conflicting(id, &cs, node));
                }
            }
        }
    }
    let replied_after_kill = acks.iter().any(|a| a.0 > auth.t);
    if let Some((via, _)) = capture.first_reply.filter(|_| replied_after_kill)
        && via != node
    {
        r.push(Reason::new(
            Code::ReplyNotViaPromoted,
            format!("first reply after the kill via {via}, {role} {node}"),
        ));
    }
    r
}

#[cfg(test)]
mod tests {
    //! Boundary rules not worth a fixture each. The main cases live in
    //! acceptance/fixtures and run through the binary.
    use super::*;
    use crate::client_log::{ClientEvent, ClientLogHeader};
    use crate::guest_frames::GuestFrames;
    use crate::verdict::Kind;
    use bennu_wire::RecordSummary;

    const NONCE: u64 = 1;

    /// A consistent client log with one send/ack pair per ack time.
    fn client(ack_times: &[u64], end: EndReason) -> ClientLog {
        let mut events = vec![ClientEvent::Connect { t: 0 }];
        for (i, &t) in ack_times.iter().enumerate() {
            let seq = i as u64 + 1;
            events.push(ClientEvent::Send {
                t,
                seq,
                checksum: 0,
            });
            events.push(ClientEvent::Ack {
                t,
                seq,
                checksum: 0,
            });
        }
        events.push(ClientEvent::End {
            t: 10_000,
            reason: end,
            detail: String::new(),
        });
        ClientLog {
            header: ClientLogHeader {
                nonce: NONCE,
                server: "s".into(),
                count: ack_times.len() as u64 + u64::from(end != EndReason::Done),
                payload_bytes: 0,
                interval_ns: 0,
                reply_timeout_ns: 1,
            },
            events,
        }
    }

    fn manifest() -> Manifest {
        Manifest {
            nonce: NONCE,
            min_acks_before_kill: 1,
            primary: "p".into(),
            standbys: vec!["s".into(), "s2".into()],
            links: vec![("p-up".into(), "p".into())],
            crash_point: None,
            expect: None,
        }
    }

    /// A rig log for a clean failover to `s`, killed after ack 1, with the
    /// capture summaries stamped after the query (done at 20_000).
    fn rig(kill_t: u64) -> RigLog {
        let emitted = |node: &str, count| RigEvent::EmittedAfterKill {
            t: 30_000,
            node: node.into(),
            count,
        };
        RigLog {
            version: 2,
            events: vec![
                RigEvent::LinkDown {
                    t: kill_t - 1,
                    link: "p-up".into(),
                    after_ack: None,
                },
                RigEvent::Kill {
                    t: kill_t,
                    node: "p".into(),
                    after_ack: Some(1),
                },
                RigEvent::Dead {
                    t: kill_t,
                    node: "p".into(),
                },
                RigEvent::Promoted {
                    t: kill_t,
                    node: "s".into(),
                    seen: None,
                },
                RigEvent::FirstReplyAfterKill {
                    t: 30_000,
                    node: "s".into(),
                    frame_t: kill_t + 1,
                },
                emitted("p", 0),
                emitted("s", 1),
                emitted("s2", 0),
            ],
        }
    }

    fn holding(seqs: &[u64]) -> QueryResult {
        QueryResult {
            node: "s".into(),
            start: 15_000,
            done: 20_000,
            outcome: QueryOutcome::Records(
                seqs.iter()
                    .map(|&seq| RecordSummary {
                        id: TxnId { nonce: NONCE, seq },
                        checksum: 0,
                    })
                    .collect(),
            ),
        }
    }

    fn run(c: &ClientLog, r: &RigLog, q: &QueryResult) -> Verdict {
        check(&Evidence {
            client: c,
            manifest: &manifest(),
            rig: r,
            query: Some(q),
            frames: None,
        })
    }

    fn codes(v: &Verdict) -> Vec<Code> {
        v.reasons().iter().map(|r| r.code).collect()
    }

    #[test]
    fn the_base_case_passes() {
        let v = run(
            &client(&[10, 60], EndReason::Done),
            &rig(50),
            &holding(&[1, 2]),
        );
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
        assert_eq!((v.acks_before_kill, v.failover_latency_ns), (1, Some(10)));
    }

    #[test]
    fn an_ack_at_the_kill_instant_counts_as_before() {
        let v = run(
            &client(&[10, 50], EndReason::Done),
            &rig(50),
            &holding(&[1, 2]),
        );
        assert_eq!(codes(&v), [Code::ClientIdleAfterKill], "{}", v.render());
        assert_eq!((v.acks_before_kill, v.failover_latency_ns), (2, None));
    }

    #[test]
    fn a_dead_line_before_the_kill_breaks_the_rig_log() {
        let mut r = rig(50);
        r.events.retain(|e| !matches!(e, RigEvent::Dead { .. }));
        r.events.insert(
            0,
            RigEvent::Dead {
                t: 5,
                node: "p".into(),
            },
        );
        let v = run(&client(&[10, 60], EndReason::Done), &r, &holding(&[1, 2]));
        assert_eq!(codes(&v), [Code::RigLogInconsistent], "{}", v.render());
        assert!(v.reasons()[0].detail.starts_with("after-kill"));
    }

    #[test]
    fn invalid_preconditions_hide_fail_rules() {
        // Missing ID 2 and a reset, but the primary kept emitting: the run
        // proves nothing, so only the INVALID reason is reported.
        let mut r = rig(50);
        for e in &mut r.events {
            if let RigEvent::EmittedAfterKill { node, count, .. } = e
                && node == "p"
            {
                *count = 1;
            }
        }
        let v = run(&client(&[10, 60], EndReason::Reset), &r, &holding(&[1]));
        assert_eq!(codes(&v), [Code::PrimaryEmittedAfterKill], "{}", v.render());
    }

    #[test]
    fn every_fail_rule_is_reported_not_just_the_first() {
        let mut r = rig(50);
        for e in &mut r.events {
            if let RigEvent::EmittedAfterKill { node, count, .. } = e
                && node == "s2"
            {
                *count = 2;
            }
        }
        let v = run(&client(&[10, 60, 70], EndReason::Reset), &r, &holding(&[1]));
        assert_eq!(
            codes(&v),
            [
                Code::ConnectionReset,
                Code::UnpromotedNodeEmitted,
                Code::MissingId,
                Code::MissingId
            ]
        );
    }

    #[test]
    fn the_promoted_node_may_emit() {
        let mut r = rig(50);
        for e in &mut r.events {
            if let RigEvent::EmittedAfterKill { node, count, .. } = e
                && node == "s"
            {
                *count = 9;
            }
        }
        let v = run(&client(&[10, 60], EndReason::Done), &r, &holding(&[1, 2]));
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
    }

    /// A fence run of `p` (triggered cut of p-repl at 40, fence at 50) with
    /// the guest frames `frames` and extra rig log lines `rig_tail`.
    fn fence_run(rig_tail: &str, frames: &str) -> Verdict {
        let rig = RigLog::parse(
            &format!(
                "bennu-rig-log 3\nclock realtime\n40 link-down p-repl after-ack 1\n\
                 45 link-down p-up\n50 fence p\n{rig_tail}"
            ),
            "r",
        )
        .unwrap();
        let frames = GuestFrames::parse(
            &format!(
                "bennu-guest-frames 1\nclock realtime\nuntil 30000\ncaptured p-up p\n\
                 captured s-up s\ncaptured s2-up s2\n{frames}"
            ),
            "g",
        )
        .unwrap();
        let ev = Evidence {
            client: &client(&[10, 60], EndReason::Done),
            manifest: &manifest(),
            rig: &rig,
            query: Some(&holding(&[1, 2])),
            frames: Some(&frames),
        };
        let undelivered = undelivered_after_kill(&ev);
        let v = check(&ev);
        // Information only: the verdict never depends on it.
        assert!(undelivered.iter().all(|(n, _)| n == "p"), "{undelivered:?}");
        v
    }

    #[test]
    fn a_frame_at_a_cut_stamp_is_dropped_one_at_a_restore_delivered() {
        // The primary's uplink is restored at 80 and cut again at 90.
        let tail = "70 promoted s rarp 55\n80 link-up p-up\n90 link-down p-up\n";
        let frames = |p_late: u64| {
            format!(
                "5 p-up reply\n55 s-up other\n58 s-up reply\n60 p-up other\n{p_late} p-up other\n"
            )
        };
        let cut = fence_run(tail, &frames(90));
        assert_eq!(cut.kind(), Kind::Pass, "{}", cut.render());
        let restored = fence_run(tail, &frames(80));
        assert_eq!(
            codes(&restored),
            [Code::TwoEmitters],
            "{}",
            restored.render()
        );
        assert_eq!(restored.reasons()[0].detail, "p s 5 55 80");
    }

    #[test]
    fn attempts_of_a_fenced_node_are_information() {
        let rig = RigLog::parse(
            "bennu-rig-log 3\nclock realtime\n40 link-down p-repl after-ack 1\n\
             45 link-down p-up\n50 fence p\n",
            "r",
        )
        .unwrap();
        let frames = GuestFrames::parse(
            "bennu-guest-frames 1\nclock realtime\nuntil 1\ncaptured p-up p\n\
             captured s-up s\n45 p-up other\n50 p-up other\n60 p-up reply\n61 s-up reply\n",
            "g",
        )
        .unwrap();
        let ev = Evidence {
            client: &client(&[10, 60], EndReason::Done),
            manifest: &manifest(),
            rig: &rig,
            query: None,
            frames: Some(&frames),
        };
        // The frame at 45 precedes the fence; 50 is at its instant.
        assert_eq!(undelivered_after_kill(&ev), [("p".to_string(), 2)]);
    }
}
