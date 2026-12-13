//! The survival checker: a pure function from run evidence to a verdict
//! (TESTING.md "Verdicts"; rules in acceptance/FORMATS.md, "Checker rules").
//!
//! Order: consistency of the client and rig logs first (a log that breaks
//! one is reported alone: nothing else in it can be trusted), then the
//! preconditions; if any fails the verdict is INVALID and FAIL rules are not
//! evaluated, because a run that proves nothing cannot show a system bug
//! either. Within a class every violated rule is reported, not just the
//! first.

use std::collections::BTreeMap;

use remus_wire::{RecordSummary, TxnId};

use crate::client_log::{ClientLog, EndReason};
use crate::manifest::Manifest;
use crate::query::{QueryOutcome, QueryResult};
use crate::rig_log::{RigEvent, RigLog};
use crate::text::fmt_nonce;
use crate::verdict::{Code, Reason, Verdict};

pub struct Evidence<'a> {
    pub client: &'a ClientLog,
    pub manifest: &'a Manifest,
    pub rig: &'a RigLog,
    /// Absent when the rig had no promoted node to query.
    pub query: Option<&'a QueryResult>,
}

/// Acks are (t, seq, checksum). An ack stamped exactly at the kill counts
/// as before it: it cannot be a reply from the node that took over.
type Ack = (u64, u64, u32);

pub fn check(ev: &Evidence) -> Verdict {
    let primary = ev.manifest.primary.as_str();
    let acks: Vec<Ack> = ev.client.acks().collect();
    let kill = ev.rig.kill_of(primary);
    let kill_t = kill.map(|k| k.0);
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

    let invalid = preconditions(
        ev,
        kill,
        &acks,
        acks_before_kill,
        first_ack_after,
        &promoted,
    );
    if !invalid.is_empty() {
        return verdict(invalid);
    }
    let kill_t = kill_t.expect("preconditions guarantee a kill");
    verdict(rules(ev, kill_t, &acks, &promoted))
}

fn preconditions(
    ev: &Evidence,
    kill: Option<(u64, Option<u64>)>,
    acks: &[Ack],
    acks_before_kill: u64,
    first_ack_after: Option<u64>,
    promoted: &[&str],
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
    let end = ev.client.end();
    match end {
        None => r.push(Reason::new(
            Code::ClientLogIncomplete,
            "no 'end' line: the client did not finish",
        )),
        Some((_, EndReason::ConnectFailed, d)) => r.push(Reason::new(Code::ClientConnectFailed, d)),
        Some(_) => {}
    }

    let Some((kill_t, trigger)) = kill else {
        r.push(Reason::new(
            Code::NoKill,
            format!("no 'kill {primary}' in the rig log"),
        ));
        return r;
    };
    match trigger {
        None => r.push(Reason::new(
            Code::KillTriggerMismatch,
            format!("'kill {primary}' has no after-ack trigger"),
        )),
        Some(seq) if seq != m.min_acks_before_kill => r.push(Reason::new(
            Code::KillTriggerMismatch,
            format!(
                "kill after-ack {seq}, but the rig kills on ack {} (min-acks-before-kill)",
                m.min_acks_before_kill
            ),
        )),
        Some(seq) if !acks.iter().any(|a| a.1 == seq && a.0 <= kill_t) => r.push(Reason::new(
            Code::KillTriggerMismatch,
            format!("kill after-ack {seq}, but the client log has no ack {seq} by the kill"),
        )),
        Some(_) => {}
    }
    if let Some(name) = &m.crash_point
        && !crash_point_noted(ev.rig, name, kill_t)
    {
        r.push(Reason::new(Code::CrashPointNotReached, name.clone()));
    }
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
    for node in std::iter::once(primary).chain(m.standbys.iter().map(String::as_str)) {
        match emitted_after_kill(ev.rig, node) {
            None => r.push(Reason::new(
                Code::NoCaptureEvidence,
                format!("no 'emitted-after-kill {node}' in the rig log"),
            )),
            Some((_, n)) if node == primary && n > 0 => r.push(Reason::new(
                Code::PrimaryEmittedAfterKill,
                format!("{n} frames from {primary} after the kill"),
            )),
            Some(_) => {}
        }
    }
    match (first_ack_after, first_reply(ev.rig)) {
        (Some(_), None) => r.push(Reason::new(
            Code::NoCaptureEvidence,
            "client got a reply after the kill but the rig log has no 'first-reply-after-kill'",
        )),
        // The client cannot receive a reply before the switch carried it: an
        // earlier ack is a reply the capture did not attribute, e.g. one the
        // primary sent before it died.
        (Some(ack_t), Some((_, frame_t))) if ack_t < frame_t => r.push(Reason::new(
            Code::AckBeforeReplyFrame,
            format!("first ack after the kill at {ack_t}, first reply frame at {frame_t}"),
        )),
        _ => {}
    }
    if let Some(q) = ev.query {
        r.extend(duplicate_records(q));
    }
    if let [node] = promoted {
        match ev.query {
            None => r.push(Reason::new(
                Code::NoQueryEvidence,
                format!("node {node} was promoted but not queried"),
            )),
            Some(q) => {
                if q.node != *node {
                    r.push(Reason::new(
                        Code::QueryWrongNode,
                        format!("queried {}, promoted {node}", q.node),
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
                for e in &ev.rig.events {
                    let summary = matches!(
                        e,
                        RigEvent::EmittedAfterKill { .. } | RigEvent::FirstReplyAfterKill { .. }
                    );
                    if summary && e.t() < q.done {
                        let line = e.line();
                        r.push(Reason::new(
                            Code::CaptureTooEarly,
                            format!(
                                "'{}' before the query was done at {}",
                                line.trim_end(),
                                q.done
                            ),
                        ));
                    }
                }
            }
        }
    }
    r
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
fn link_ends_down(rig: &RigLog, link: &str) -> bool {
    let last = rig.events.iter().fold(None, |state, e| match e {
        RigEvent::LinkDown { link: l, .. } if l == link => Some(false),
        RigEvent::LinkUp { link: l, .. } if l == link => Some(true),
        _ => state,
    });
    last == Some(false)
}

/// (stamp, count) of the node's capture summary.
fn emitted_after_kill(rig: &RigLog, node: &str) -> Option<(u64, u64)> {
    rig.events.iter().find_map(|e| match e {
        RigEvent::EmittedAfterKill { t, node: n, count } if n == node => Some((*t, *count)),
        _ => None,
    })
}

/// (node, frame time) of the first reply after the kill.
fn first_reply(rig: &RigLog) -> Option<(&str, u64)> {
    rig.events.iter().find_map(|e| match e {
        RigEvent::FirstReplyAfterKill { node, frame_t, .. } => Some((node.as_str(), *frame_t)),
        _ => None,
    })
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

fn rules(ev: &Evidence, kill_t: u64, acks: &[Ack], promoted: &[&str]) -> Vec<Reason> {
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
        if Some(standby.as_str()) != node
            && let Some((_, n)) = emitted_after_kill(ev.rig, standby).filter(|e| e.1 > 0)
        {
            r.push(Reason::new(
                Code::UnpromotedNodeEmitted,
                format!("{standby} emitted {n} frames after the kill"),
            ));
        }
    }
    let Some(node) = node else { return r };
    let query = ev
        .query
        .expect("preconditions guarantee a query of the promoted node");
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
    let replied_after_kill = acks.iter().any(|a| a.0 > kill_t);
    if let Some((via, _)) = first_reply(ev.rig).filter(|_| replied_after_kill)
        && via != node
    {
        r.push(Reason::new(
            Code::ReplyNotViaPromoted,
            format!("first reply after the kill via {via}, promoted {node}"),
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
    use crate::verdict::Kind;
    use remus_wire::RecordSummary;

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
            events: vec![
                RigEvent::LinkDown {
                    t: kill_t - 1,
                    link: "p-up".into(),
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
}
