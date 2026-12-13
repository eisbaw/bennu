//! The survival checker: a pure function from run evidence to a verdict
//! (TESTING.md "Verdicts"; rules in acceptance/FORMATS.md, "Checker rules").
//!
//! Preconditions are checked first; if any fails the verdict is INVALID and
//! FAIL rules are not evaluated, because a run that proves nothing cannot
//! show a system bug either. Within a class every violated rule is reported,
//! not just the first.

use std::collections::HashMap;

use remus_wire::TxnId;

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

pub fn check(ev: &Evidence) -> Verdict {
    let m = ev.manifest;
    let primary = m.primary.as_str();
    let acks: Vec<(u64, u64, u32)> = ev.client.acks().collect();
    let kill_t = ev.rig.events.iter().find_map(|e| match e {
        RigEvent::Kill { t, node } if node == primary => Some(*t),
        _ => None,
    });
    let acks_before_kill = kill_t.map_or(0, |k| acks.iter().filter(|a| a.0 < k).count() as u64);
    let first_ack_after_kill = kill_t.and_then(|k| acks.iter().find(|a| a.0 >= k).map(|a| a.0 - k));
    let verdict = |reasons| {
        Verdict::new(
            reasons,
            acks.len() as u64,
            acks_before_kill,
            first_ack_after_kill,
        )
    };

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
        kill_t,
        acks_before_kill,
        first_ack_after_kill.is_some(),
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
    kill_t: Option<u64>,
    acks_before_kill: u64,
    ack_after_kill: bool,
    promoted: &[&str],
) -> Vec<Reason> {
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

    let Some(kill_t) = kill_t else {
        r.push(Reason::new(
            Code::NoKill,
            format!("no 'kill {primary}' in the rig log"),
        ));
        return r;
    };
    let after = |e: &&RigEvent| e.t() >= kill_t;
    let pid_gone = ev
        .rig
        .events
        .iter()
        .filter(after)
        .any(|e| matches!(e, RigEvent::PidGone { node, .. } if node == primary));
    if !pid_gone {
        r.push(Reason::new(
            Code::KillIncomplete,
            format!("no 'pid-gone {primary}' after the kill"),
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
    match emitted_after_kill(ev.rig, primary) {
        None => r.push(Reason::new(
            Code::NoCaptureEvidence,
            format!("no 'emitted-after-kill {primary}' in the rig log"),
        )),
        Some(0) => {}
        Some(n) => r.push(Reason::new(
            Code::PrimaryEmittedAfterKill,
            format!("{n} frames from {primary} after the kill"),
        )),
    }
    if ack_after_kill && first_reply_node(ev.rig).is_none() {
        r.push(Reason::new(
            Code::NoCaptureEvidence,
            "client got a reply after the kill but the rig log has no 'first-reply-after-kill'",
        ));
    }
    if let [node] = promoted {
        match ev.query {
            None => r.push(Reason::new(
                Code::NoQueryEvidence,
                format!("node {node} was promoted but not queried"),
            )),
            Some(q) if q.node != *node => r.push(Reason::new(
                Code::QueryWrongNode,
                format!("queried {}, promoted {node}", q.node),
            )),
            Some(_) => {}
        }
    }
    r
}

/// The link's last event is link-down. The rig may cut links just before
/// or after the SIGKILL, so the order relative to the kill is not checked.
fn link_ends_down(rig: &RigLog, link: &str) -> bool {
    let last = rig.events.iter().fold(None, |state, e| match e {
        RigEvent::LinkDown { link: l, .. } if l == link => Some(false),
        RigEvent::LinkUp { link: l, .. } if l == link => Some(true),
        _ => state,
    });
    last == Some(false)
}

fn emitted_after_kill(rig: &RigLog, node: &str) -> Option<u64> {
    rig.events.iter().find_map(|e| match e {
        RigEvent::EmittedAfterKill { node: n, count, .. } if n == node => Some(*count),
        _ => None,
    })
}

fn first_reply_node(rig: &RigLog) -> Option<&str> {
    rig.events.iter().find_map(|e| match e {
        RigEvent::FirstReplyAfterKill { node, .. } => Some(node.as_str()),
        _ => None,
    })
}

fn rules(ev: &Evidence, kill_t: u64, acks: &[(u64, u64, u32)], promoted: &[&str]) -> Vec<Reason> {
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
            return r;
        }
        [node] => *node,
        many => {
            r.push(Reason::new(Code::MultiplePromotedNodes, many.join(" ")));
            return r;
        }
    };
    let query = ev
        .query
        .expect("preconditions guarantee a query of the promoted node");
    match &query.outcome {
        QueryOutcome::Error(e) => r.push(Reason::new(Code::QueryFailed, e.as_str())),
        QueryOutcome::Records(records) => {
            // Records of any other nonce are ignored: leftovers of an earlier
            // run must not count as present.
            let held: HashMap<TxnId, u32> = records.iter().map(|s| (s.id, s.checksum)).collect();
            for &(_, seq, acked) in acks {
                let id = TxnId {
                    nonce: ev.manifest.nonce,
                    seq,
                };
                match held.get(&id) {
                    None => r.push(Reason::new(Code::MissingId, id.to_string())),
                    Some(&c) if c != acked => r.push(Reason::new(
                        Code::ChecksumMismatch,
                        format!("{id} acknowledged {acked:08x}, {node} holds {c:08x}"),
                    )),
                    Some(_) => {}
                }
            }
        }
    }
    let replied_after_kill = acks.iter().any(|a| a.0 >= kill_t);
    if let Some(via) = first_reply_node(ev.rig).filter(|_| replied_after_kill)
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

    fn client(ack_times: &[u64], end: EndReason) -> ClientLog {
        let mut events = vec![ClientEvent::Connect { t: 0 }];
        for (i, &t) in ack_times.iter().enumerate() {
            let seq = i as u64 + 1;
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
            },
            events,
        }
    }

    fn manifest() -> Manifest {
        Manifest {
            nonce: NONCE,
            min_acks_before_kill: 1,
            primary: "p".into(),
            standbys: vec!["s".into()],
            links: vec![("p-up".into(), "p".into())],
        }
    }

    fn rig(kill_t: u64, extra: Vec<RigEvent>) -> RigLog {
        let mut events = vec![
            RigEvent::LinkDown {
                t: kill_t - 1,
                link: "p-up".into(),
            },
            RigEvent::Kill {
                t: kill_t,
                node: "p".into(),
            },
            RigEvent::PidGone {
                t: kill_t,
                node: "p".into(),
            },
            RigEvent::Promoted {
                t: kill_t,
                node: "s".into(),
            },
            RigEvent::FirstReplyAfterKill {
                t: kill_t,
                node: "s".into(),
            },
            RigEvent::EmittedAfterKill {
                t: kill_t,
                node: "p".into(),
                count: 0,
            },
        ];
        events.extend(extra);
        RigLog { events }
    }

    fn holding(seqs: &[u64]) -> QueryResult {
        QueryResult {
            node: "s".into(),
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

    #[test]
    fn an_ack_at_the_kill_instant_counts_as_after() {
        let v = run(
            &client(&[10, 50], EndReason::Done),
            &rig(50, vec![]),
            &holding(&[1, 2]),
        );
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
        assert_eq!((v.acks_before_kill, v.failover_latency_ns), (1, Some(0)));
    }

    #[test]
    fn a_link_cut_just_before_the_sigkill_is_accepted() {
        // rig() downs the link at kill_t - 1.
        let v = run(
            &client(&[10, 60], EndReason::Done),
            &rig(50, vec![]),
            &holding(&[1, 2]),
        );
        assert_eq!(v.kind(), Kind::Pass, "{}", v.render());
    }

    #[test]
    fn a_pid_seen_gone_before_the_kill_does_not_confirm_it() {
        let mut r = rig(50, vec![]);
        r.events.retain(|e| !matches!(e, RigEvent::PidGone { .. }));
        r.events.insert(
            0,
            RigEvent::PidGone {
                t: 5,
                node: "p".into(),
            },
        );
        let v = run(&client(&[10, 60], EndReason::Done), &r, &holding(&[1, 2]));
        assert_eq!(v.reasons()[0].code, Code::KillIncomplete, "{}", v.render());
    }

    #[test]
    fn invalid_preconditions_hide_fail_rules() {
        // Missing ID 2 and a reset, but the primary kept emitting: the run
        // proves nothing, so only the INVALID reason is reported.
        let mut r = rig(50, vec![]);
        for e in &mut r.events {
            if let RigEvent::EmittedAfterKill { count, .. } = e {
                *count = 1;
            }
        }
        let v = run(&client(&[10, 60], EndReason::Reset), &r, &holding(&[1]));
        assert_eq!(v.kind(), Kind::Invalid, "{}", v.render());
        assert!(
            v.reasons()
                .iter()
                .all(|x| x.code == Code::PrimaryEmittedAfterKill)
        );
    }

    #[test]
    fn every_fail_rule_is_reported_not_just_the_first() {
        let v = run(
            &client(&[10, 60, 70], EndReason::Reset),
            &rig(50, vec![]),
            &holding(&[1]),
        );
        let codes: Vec<Code> = v.reasons().iter().map(|r| r.code).collect();
        assert_eq!(
            codes,
            [Code::ConnectionReset, Code::MissingId, Code::MissingId]
        );
    }
}
