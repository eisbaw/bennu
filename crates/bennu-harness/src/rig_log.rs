//! Rig log v3 (acceptance/FORMATS.md, "Rig log"): timestamped facts the
//! rig observed. The rig appends and flushes one line per event, stamped
//! with the time it writes the line, so stamps never decrease. Version 2
//! (capture summaries, no fence, trigger on link-down or observed
//! promotion) is still read.

use std::collections::BTreeSet;

use crate::text::{self, CLOCK, Doc, ParseError, Violation};

pub const MAGIC: &str = "bennu-rig-log";
pub const VERSION: u32 = 3;
/// Versions this reader accepts, oldest first.
const READS: [u32; 2] = [2, VERSION];
/// Header lines before the first event; event i is on line HEADER_LINES + 1 + i.
pub const HEADER_LINES: usize = 2;

/// How the rig saw that a node promoted itself. Never the node's own
/// report: its frames on the wire or its QEMU's run state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// The node's first RARP (QEMU's announce-self) in the switch capture.
    Rarp,
    /// The first `query-status` poll of the node's QEMU answering running.
    QueryStatus,
}

impl Seen {
    pub fn as_str(self) -> &'static str {
        match self {
            Seen::Rarp => "rarp",
            Seen::QueryStatus => "query-status",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RigEvent {
    /// SIGKILL sent to the node's QEMU (or power pulled), after its links
    /// were cut. `after_ack` is the client ack (seq) that triggered it.
    Kill {
        t: u64,
        node: String,
        after_ack: Option<u64>,
    },
    /// The node's QEMU process was reaped.
    Dead {
        t: u64,
        node: String,
    },
    /// The node's switch ports are cut by a fence; the node keeps running.
    Fence {
        t: u64,
        node: String,
    },
    /// The link is cut. `after_ack`: this cut is the fault of a fence run,
    /// triggered by that client ack.
    LinkDown {
        t: u64,
        link: String,
        after_ack: Option<u64>,
    },
    LinkUp {
        t: u64,
        link: String,
    },
    /// A process of a node is frozen (SIGSTOP, every thread seen stopped)
    /// while its links stay up: the fault of a fence run (version 3),
    /// triggered by that client ack. `process` is `<node>-<name>`.
    Freeze {
        t: u64,
        process: String,
        after_ack: Option<u64>,
    },
    /// A planted bug `what` armed in `process` (named <node>-<name>) with its
    /// links up: the fault of a kept run, triggered by that client ack
    /// (TASK-0169).
    Plant {
        t: u64,
        process: String,
        what: String,
        after_ack: Option<u64>,
    },
    /// The link's netem changed to the weather step `label` (version 3;
    /// the run's `weather` schedule says what it is). `after_ack`: this
    /// step is the run's fault, triggered by that client ack.
    Weather {
        t: u64,
        link: String,
        label: String,
        after_ack: Option<u64>,
    },
    /// The node serves the guest. `seen: None`: the rig promoted it at `t`.
    /// `Some((how, seen_t))`: the node promoted itself at or before
    /// `seen_t`, as the rig observed.
    Promoted {
        t: u64,
        node: String,
        seen: Option<(Seen, u64)>,
    },
    /// Version 2 capture summary: guest frames the node's links emitted
    /// after the kill, counted at the node side of the cut, up to `t`.
    EmittedAfterKill {
        t: u64,
        node: String,
        count: u64,
    },
    /// Version 2 capture summary: the node whose uplink carried the first
    /// reply to the client after the kill, and that frame's time.
    FirstReplyAfterKill {
        t: u64,
        node: String,
        frame_t: u64,
    },
    /// The witness's lease as the rig read it from the witness's state
    /// file (TASK-0154): the term and its holder. The first and the last
    /// judge `expect protected`.
    Lease {
        t: u64,
        term: u64,
        holder: String,
    },
    /// Free text for humans; the checker ignores it.
    Note {
        t: u64,
        text: String,
    },
}

impl RigEvent {
    pub fn t(&self) -> u64 {
        match self {
            RigEvent::Kill { t, .. }
            | RigEvent::Dead { t, .. }
            | RigEvent::Fence { t, .. }
            | RigEvent::LinkDown { t, .. }
            | RigEvent::LinkUp { t, .. }
            | RigEvent::Freeze { t, .. }
            | RigEvent::Plant { t, .. }
            | RigEvent::Weather { t, .. }
            | RigEvent::Lease { t, .. }
            | RigEvent::Promoted { t, .. }
            | RigEvent::EmittedAfterKill { t, .. }
            | RigEvent::FirstReplyAfterKill { t, .. }
            | RigEvent::Note { t, .. } => *t,
        }
    }

    /// The trigger this event carries, if any (`after-ack <seq>`).
    pub fn after_ack(&self) -> Option<u64> {
        match self {
            RigEvent::Kill { after_ack, .. }
            | RigEvent::LinkDown { after_ack, .. }
            | RigEvent::Freeze { after_ack, .. }
            | RigEvent::Plant { after_ack, .. }
            | RigEvent::Weather { after_ack, .. } => *after_ack,
            _ => None,
        }
    }

    /// The event as one newline-terminated line.
    pub fn line(&self) -> String {
        let trigger = |a: &Option<u64>| a.map_or(String::new(), |s| format!(" after-ack {s}"));
        match self {
            RigEvent::Kill { t, node, after_ack } => {
                format!("{t} kill {node}{}\n", trigger(after_ack))
            }
            RigEvent::Dead { t, node } => format!("{t} dead {node}\n"),
            RigEvent::Fence { t, node } => format!("{t} fence {node}\n"),
            RigEvent::LinkDown { t, link, after_ack } => {
                format!("{t} link-down {link}{}\n", trigger(after_ack))
            }
            RigEvent::LinkUp { t, link } => format!("{t} link-up {link}\n"),
            RigEvent::Freeze {
                t,
                process,
                after_ack,
            } => format!("{t} freeze {process}{}\n", trigger(after_ack)),
            RigEvent::Plant {
                t,
                process,
                what,
                after_ack,
            } => format!("{t} plant {process} {what}{}\n", trigger(after_ack)),
            RigEvent::Weather {
                t,
                link,
                label,
                after_ack,
            } => format!("{t} weather {link} {label}{}\n", trigger(after_ack)),
            RigEvent::Lease { t, term, holder } => format!("{t} lease {term} {holder}\n"),
            RigEvent::Promoted {
                t,
                node,
                seen: None,
            } => format!("{t} promoted {node}\n"),
            RigEvent::Promoted {
                t,
                node,
                seen: Some((how, seen_t)),
            } => format!("{t} promoted {node} {} {seen_t}\n", how.as_str()),
            RigEvent::EmittedAfterKill { t, node, count } => {
                format!("{t} emitted-after-kill {node} {count}\n")
            }
            RigEvent::FirstReplyAfterKill { t, node, frame_t } => {
                format!("{t} first-reply-after-kill {node} {frame_t}\n")
            }
            RigEvent::Note { t, text } => format!("{t} note {}\n", text::one_line(text)),
        }
    }

    /// Events that may appear once per key: (kind, key).
    fn unique_key(&self) -> Option<(&'static str, &str)> {
        match self {
            RigEvent::Kill { node, .. } => Some(("kill", node)),
            RigEvent::Dead { node, .. } => Some(("dead", node)),
            RigEvent::Fence { node, .. } => Some(("fence", node)),
            RigEvent::Promoted { node, .. } => Some(("promoted", node)),
            RigEvent::EmittedAfterKill { node, .. } => Some(("emitted-after-kill", node)),
            RigEvent::FirstReplyAfterKill { .. } => Some(("first-reply-after-kill", "")),
            RigEvent::LinkDown { .. }
            | RigEvent::LinkUp { .. }
            | RigEvent::Freeze { .. }
            | RigEvent::Plant { .. }
            | RigEvent::Weather { .. }
            | RigEvent::Lease { .. }
            | RigEvent::Note { .. } => None,
        }
    }
}

/// The two header lines a rig writes before appending events.
pub fn header() -> String {
    format!("{MAGIC} {VERSION}\nclock {CLOCK}\n")
}

/// What took authority from the primary, or, in a run where it keeps it,
/// the fault the run is judged from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityKind {
    Kill,
    Fence,
    /// No kill or fence of the primary, and the manifest declares that
    /// none is promoted: the reference instant is the triggered fault (a
    /// kept run, acceptance/FORMATS.md "Checker rules").
    Kept,
}

impl AuthorityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthorityKind::Kill => "kill",
            AuthorityKind::Fence => "fence",
            AuthorityKind::Kept => "fault",
        }
    }
}

/// The authority change: the kill or the fence of the primary ("the kill"
/// in acceptance/FORMATS.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authority {
    pub t: u64,
    pub kind: AuthorityKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigLog {
    /// Format version the log was written in: 2 carries capture
    /// summaries, 3 has a guest frames file beside it.
    pub version: u32,
    pub events: Vec<RigEvent>,
}

impl Default for RigLog {
    fn default() -> Self {
        RigLog {
            version: VERSION,
            events: vec![],
        }
    }
}

impl RigLog {
    pub fn render(&self) -> String {
        let mut s = format!("{MAGIC} {}\nclock {CLOCK}\n", self.version);
        for e in &self.events {
            s.push_str(&e.line());
        }
        s
    }

    /// The first kill or fence of `node`. The rule `one-authority-change`
    /// keeps a consistent log from having both.
    pub fn authority_change(&self, node: &str) -> Option<Authority> {
        self.events.iter().find_map(|e| match e {
            RigEvent::Kill { t, node: n, .. } if n == node => Some(Authority {
                t: *t,
                kind: AuthorityKind::Kill,
            }),
            RigEvent::Fence { t, node: n } if n == node => Some(Authority {
                t: *t,
                kind: AuthorityKind::Fence,
            }),
            _ => None,
        })
    }

    /// The kill of `node`: its time and trigger.
    pub fn kill_of(&self, node: &str) -> Option<(u64, Option<u64>)> {
        self.events.iter().find_map(|e| match e {
            RigEvent::Kill {
                t,
                node: n,
                after_ack,
            } if n == node => Some((*t, *after_ack)),
            _ => None,
        })
    }

    /// The fault of a fence run: the first `link-down`, `freeze` or
    /// `weather` carrying a trigger, (its time, the triggering seq).
    pub fn triggered_fault(&self) -> Option<(u64, u64)> {
        self.events.iter().find_map(|e| match e {
            RigEvent::LinkDown {
                t,
                after_ack: Some(seq),
                ..
            }
            | RigEvent::Freeze {
                t,
                after_ack: Some(seq),
                ..
            }
            | RigEvent::Plant {
                t,
                after_ack: Some(seq),
                ..
            }
            | RigEvent::Weather {
                t,
                after_ack: Some(seq),
                ..
            } => Some((*t, *seq)),
            _ => None,
        })
    }

    /// The line carrying `after-ack` (the rule `one-trigger` allows one):
    /// (its time, the triggering seq).
    pub fn trigger(&self) -> Option<(u64, u64)> {
        self.events
            .iter()
            .find_map(|e| e.after_ack().map(|seq| (e.t(), seq)))
    }

    /// Whether `link` is cut at `t`: its last `link-down` or `link-up`
    /// stamped at or before `t` (log order) is a `link-down`.
    pub fn cut_at(&self, link: &str, t: u64) -> bool {
        self.events
            .iter()
            .take_while(|e| e.t() <= t)
            .fold(false, |cut, e| match e {
                RigEvent::LinkDown { link: l, .. } if l == link => true,
                RigEvent::LinkUp { link: l, .. } if l == link => false,
                _ => cut,
            })
    }

    /// The first broken consistency rule (acceptance/FORMATS.md, "Rig log
    /// rules"), if any. `primary` is the manifest's primary: events that
    /// describe the time after its kill or fence must not precede it.
    pub fn first_violation(&self, primary: &str) -> Option<Violation> {
        let change_t = self.authority_change(primary).map(|a| a.t);
        let mut last_t = 0;
        let mut seen = BTreeSet::new();
        let mut changes = 0;
        let mut triggers = 0;
        for (i, e) in self.events.iter().enumerate() {
            let line = HEADER_LINES + 1 + i;
            let v = |rule, msg: String| Some(Violation { rule, line, msg });
            if e.t() < last_t {
                return v(
                    "time-order",
                    format!("t {} is before the previous event's {last_t}", e.t()),
                );
            }
            last_t = e.t();
            if let Some(key) = e.unique_key()
                && !seen.insert(key)
            {
                let what = [key.0, key.1].join(" ");
                return v(
                    "unique-per-key",
                    format!("a second '{}' line", what.trim_end()),
                );
            }
            if matches!(e, RigEvent::Kill { node, .. } | RigEvent::Fence { node, .. } if node == primary)
            {
                changes += 1;
                if changes > 1 {
                    return v(
                        "one-authority-change",
                        format!("both a kill and a fence of {primary}"),
                    );
                }
            }
            if e.after_ack().is_some() {
                triggers += 1;
                if triggers > 1 {
                    return v("one-trigger", "a second line with after-ack".into());
                }
            }
            let Some(change_t) = change_t else { continue };
            let when = match e {
                RigEvent::Dead { node, t } if node == primary => Some(*t),
                RigEvent::Promoted { t, seen: None, .. } | RigEvent::EmittedAfterKill { t, .. } => {
                    Some(*t)
                }
                RigEvent::FirstReplyAfterKill { frame_t, .. } => Some(*frame_t),
                _ => None,
            };
            if let Some(w) = when.filter(|w| *w < change_t) {
                return v(
                    "after-kill",
                    format!(
                        "{} at {w} is before the kill at {change_t}",
                        e.line().trim_end()
                    ),
                );
            }
        }
        self.reply_uncounted()
    }

    /// Rule `reply-counted`: the node that carried the first reply after the
    /// kill emitted at least that frame, so its `emitted-after-kill` is >= 1.
    fn reply_uncounted(&self) -> Option<Violation> {
        let (i, node) = self.events.iter().enumerate().find_map(|(i, e)| match e {
            RigEvent::FirstReplyAfterKill { node, .. } => Some((i, node)),
            _ => None,
        })?;
        let counted = self.events.iter().any(|e| {
            matches!(e, RigEvent::EmittedAfterKill { node: n, count, .. } if n == node && *count >= 1)
        });
        (!counted).then(|| Violation {
            rule: "reply-counted",
            line: HEADER_LINES + 1 + i,
            msg: format!(
                "the first reply came via {node}, but no emitted-after-kill {node} counts it"
            ),
        })
    }

    pub fn parse(text: &str, file: &str) -> Result<Self, ParseError> {
        let (mut doc, version) = Doc::versioned(text, file, MAGIC, &READS)?;
        let (no, clock) = doc.keyed("clock")?;
        if clock != CLOCK {
            return Err(doc.err(
                no,
                format!("unsupported clock '{clock}' (only '{CLOCK}' is defined)"),
            ));
        }
        let mut events = Vec::new();
        while let Some((no, line)) = doc.next_line() {
            events.push(parse_event(line, version).map_err(|e| doc.err(no, e))?);
        }
        Ok(RigLog { version, events })
    }
}

fn parse_event(line: &str, version: u32) -> Result<RigEvent, String> {
    let (t, rest) = line
        .split_once(' ')
        .ok_or_else(|| format!("expected '<t_ns> <event> ...', found '{line}'"))?;
    let t = text::parse_u64(t).map_err(|e| format!("timestamp: {e}"))?;
    let (kind, args) = rest.split_once(' ').unwrap_or((rest, ""));
    if kind == "note" {
        return Ok(RigEvent::Note {
            t,
            text: args.to_string(),
        });
    }
    let only = |v: u32| -> Result<(), String> {
        if version == v {
            Ok(())
        } else {
            Err(format!(
                "'{kind}' is a rig log {v} event (this log is {version})"
            ))
        }
    };
    let fields = |n: usize, usage: &str| -> Result<Vec<&str>, String> {
        text::tokens(args, n, false)
            .ok_or_else(|| format!("'{kind}' takes {usage}, found '{args}'"))
    };
    let one_name = || -> Result<String, String> { text::parse_name(fields(1, "one name")?[0]) };
    // `<name>[ after-ack <seq>]`
    let triggered = |usage: &str| -> Result<(String, Option<u64>), String> {
        match text::tokens(args, 3, false) {
            Some(p) if p[1] == "after-ack" => {
                Ok((text::parse_name(p[0])?, Some(text::parse_u64(p[2])?)))
            }
            _ => Ok((text::parse_name(fields(1, usage)?[0])?, None)),
        }
    };
    match kind {
        "kill" => {
            let (node, after_ack) = triggered("<node> [after-ack <seq>]")?;
            Ok(RigEvent::Kill { t, node, after_ack })
        }
        "dead" => Ok(RigEvent::Dead {
            t,
            node: one_name()?,
        }),
        "fence" => {
            only(3)?;
            Ok(RigEvent::Fence {
                t,
                node: one_name()?,
            })
        }
        "link-down" => {
            let (link, after_ack) = triggered("<link> [after-ack <seq>]")?;
            if after_ack.is_some() {
                only(3)?;
            }
            Ok(RigEvent::LinkDown { t, link, after_ack })
        }
        "link-up" => Ok(RigEvent::LinkUp {
            t,
            link: one_name()?,
        }),
        "freeze" => {
            only(3)?;
            match triggered("<process> after-ack <seq>")? {
                (process, Some(seq)) => Ok(RigEvent::Freeze {
                    t,
                    process,
                    after_ack: Some(seq),
                }),
                (_, None) => Err(format!(
                    "'freeze' takes <process> after-ack <seq>, found '{args}'"
                )),
            }
        }
        "plant" => {
            only(3)?;
            match args.split(' ').collect::<Vec<_>>()[..] {
                [p, w, "after-ack", s] => Ok(RigEvent::Plant {
                    t,
                    process: text::parse_name(p)?,
                    what: text::parse_name(w)?,
                    after_ack: Some(text::parse_u64(s)?),
                }),
                _ => Err(format!(
                    "'plant' takes <process> <what> after-ack <seq>, found '{args}'"
                )),
            }
        }
        "weather" => {
            only(3)?;
            let toks: Vec<&str> = args.split(' ').collect();
            let (link, label, after_ack) = match toks[..] {
                [l, b] => (l, b, None),
                [l, b, "after-ack", s] => (l, b, Some(text::parse_u64(s)?)),
                _ => {
                    return Err(format!(
                        "'weather' takes <link> <label> [after-ack <seq>], found '{args}'"
                    ));
                }
            };
            Ok(RigEvent::Weather {
                t,
                link: text::parse_name(link)?,
                label: text::parse_name(label)?,
                after_ack,
            })
        }
        "lease" => match text::tokens(args, 2, false) {
            Some(p) => only(3).and_then(|()| {
                Ok(RigEvent::Lease {
                    t,
                    term: text::parse_u64(p[0])?,
                    holder: text::parse_name(p[1])?,
                })
            }),
            None => Err(format!("'lease' takes <term> <holder>, found '{args}'")),
        },
        "promoted" => match text::tokens(args, 3, false) {
            Some(p) => {
                only(3)?;
                let how = match p[1] {
                    "rarp" => Seen::Rarp,
                    "query-status" => Seen::QueryStatus,
                    other => {
                        return Err(format!(
                            "'promoted' seen by '{other}', not rarp or query-status"
                        ));
                    }
                };
                Ok(RigEvent::Promoted {
                    t,
                    node: text::parse_name(p[0])?,
                    seen: Some((how, text::parse_u64(p[2])?)),
                })
            }
            None => Ok(RigEvent::Promoted {
                t,
                node: text::parse_name(fields(1, "<node> [rarp|query-status <seen-t>]")?[0])?,
                seen: None,
            }),
        },
        "first-reply-after-kill" => {
            only(2)?;
            let p = fields(2, "<node> <frame-t>")?;
            Ok(RigEvent::FirstReplyAfterKill {
                t,
                node: text::parse_name(p[0])?,
                frame_t: text::parse_u64(p[1])?,
            })
        }
        "emitted-after-kill" => {
            only(2)?;
            let p = fields(2, "<node> <count>")?;
            Ok(RigEvent::EmittedAfterKill {
                t,
                node: text::parse_name(p[0])?,
                count: text::parse_u64(p[1])?,
            })
        }
        _ => Err(format!("unknown rig event '{kind}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kill(t: u64) -> RigEvent {
        RigEvent::Kill {
            t,
            node: "primary".into(),
            after_ack: Some(3),
        }
    }

    fn fence(t: u64) -> RigEvent {
        RigEvent::Fence {
            t,
            node: "primary".into(),
        }
    }

    fn down(t: u64, link: &str, after_ack: Option<u64>) -> RigEvent {
        RigEvent::LinkDown {
            t,
            link: link.into(),
            after_ack,
        }
    }

    fn up(t: u64, link: &str) -> RigEvent {
        RigEvent::LinkUp {
            t,
            link: link.into(),
        }
    }

    fn log(version: u32, events: Vec<RigEvent>) -> RigLog {
        RigLog { version, events }
    }

    #[test]
    fn every_event_round_trips() {
        let n = || "primary".to_string();
        let common = || {
            vec![
                down(1, "primary-up", None),
                kill(2),
                RigEvent::Kill {
                    t: 2,
                    node: "other".into(),
                    after_ack: None,
                },
                RigEvent::Dead { t: 3, node: n() },
                up(4, "primary-up"),
                RigEvent::Promoted {
                    t: 5,
                    node: "standby".into(),
                    seen: None,
                },
            ]
        };
        let mut v2 = common();
        v2.extend([
            RigEvent::FirstReplyAfterKill {
                t: 7,
                node: "standby".into(),
                frame_t: 6,
            },
            RigEvent::EmittedAfterKill {
                t: 8,
                node: n(),
                count: 0,
            },
            RigEvent::EmittedAfterKill {
                t: 8,
                node: "standby".into(),
                count: 2,
            },
            RigEvent::Note {
                t: 9,
                text: "seed 42, netem 5ms".into(),
            },
        ]);
        let mut v3 = common();
        v3.extend([
            down(6, "primary-repl", Some(3)),
            RigEvent::Fence {
                t: 7,
                node: "other".into(),
            },
            RigEvent::Promoted {
                t: 8,
                node: "standby2".into(),
                seen: Some((Seen::Rarp, 7)),
            },
            RigEvent::Promoted {
                t: 9,
                node: "standby3".into(),
                seen: Some((Seen::QueryStatus, 9)),
            },
            RigEvent::Freeze {
                t: 10,
                process: "primary-qemu".into(),
                after_ack: Some(3),
            },
            RigEvent::Weather {
                t: 11,
                link: "primary-repl".into(),
                label: "loss-1pct".into(),
                after_ack: Some(3),
            },
            RigEvent::Weather {
                t: 12,
                link: "primary-repl".into(),
                label: "clear".into(),
                after_ack: None,
            },
            RigEvent::Plant {
                t: 13,
                process: "primary-supervisor".into(),
                what: "blind-trigger".into(),
                after_ack: Some(3),
            },
        ]);
        for l in [log(2, v2), log(VERSION, v3)] {
            assert_eq!(RigLog::parse(&l.render(), "r").unwrap(), l);
        }
        assert!(header().starts_with("bennu-rig-log 3\n"));
    }

    #[test]
    fn rejects_unknown_malformed_and_wrong_version_events() {
        let e = |v: u32, tail: &str| {
            RigLog::parse(&format!("bennu-rig-log {v}\nclock realtime\n{tail}"), "r").unwrap_err()
        };
        assert!(
            e(3, "1 reboot primary\n")
                .msg
                .contains("unknown rig event 'reboot'")
        );
        assert!(e(3, "1 kill\n").msg.contains("takes <node>"));
        assert!(e(3, "1 kill a b\n").msg.contains("takes <node>"));
        assert!(e(3, "1 kill a after-ack x\n").msg.contains("unsigned"));
        assert!(
            e(3, "1 weather primary-repl\n")
                .msg
                .contains("takes <link> <label>")
        );
        assert!(
            e(3, "1 weather primary-repl loss 1%\n")
                .msg
                .contains("takes <link> <label>")
        );
        assert!(
            e(2, "1 weather primary-repl clear\n")
                .msg
                .contains("rig log 3 event")
        );
        assert!(
            e(3, "1 link-down a after-ack\n")
                .msg
                .contains("takes <link>")
        );
        // A freeze is only ever a fault: it carries its trigger.
        assert!(
            e(3, "1 freeze primary-qemu\n")
                .msg
                .contains("takes <process> after-ack <seq>")
        );
        assert!(e(3, "1 promoted s ping 4\n").msg.contains("not rarp"));
        assert!(e(3, "1 promoted s rarp\n").msg.contains("takes <node>"));
        assert!(
            e(2, "1 first-reply-after-kill s\n")
                .msg
                .contains("<node> <frame-t>")
        );
        assert!(
            e(2, "1 emitted-after-kill primary\n")
                .msg
                .contains("<node> <count>")
        );
        assert_eq!(e(3, "1 kill p\n2 kill P\n").line, 4);
        // Each version has its own events.
        for (v, line) in [
            (3, "1 emitted-after-kill primary 0\n"),
            (3, "1 first-reply-after-kill s 1\n"),
            (2, "1 fence primary\n"),
            (2, "1 link-down primary-up after-ack 3\n"),
            (2, "1 promoted s rarp 1\n"),
            (2, "1 freeze primary-qemu after-ack 3\n"),
        ] {
            assert!(e(v, line).msg.contains("is a rig log"), "{v} {line}");
        }
        assert!(e(4, "").msg.contains("reads 2, 3"));
    }

    fn violation(events: Vec<RigEvent>) -> Option<(&'static str, usize)> {
        log(2, events)
            .first_violation("primary")
            .map(|v| (v.rule, v.line))
    }

    #[test]
    fn consistency_rules() {
        let promoted = |t| RigEvent::Promoted {
            t,
            node: "s".into(),
            seen: None,
        };
        assert_eq!(
            violation(vec![kill(5), promoted(4)]),
            Some(("time-order", 4))
        );
        assert_eq!(
            violation(vec![promoted(4), kill(5)]),
            Some(("after-kill", 3))
        );
        assert_eq!(
            violation(vec![promoted(4), fence(5)]),
            Some(("after-kill", 3))
        );
        assert_eq!(
            violation(vec![kill(5), kill(6)]),
            Some(("unique-per-key", 4))
        );
        assert_eq!(
            violation(vec![fence(5), kill(6)]),
            Some(("one-authority-change", 4))
        );
        assert_eq!(
            violation(vec![down(4, "a", Some(3)), kill(6)]),
            Some(("one-trigger", 4))
        );
        assert_eq!(
            violation(vec![kill(5), promoted(6), promoted(7)]),
            Some(("unique-per-key", 5))
        );
        // An observed promotion before the kill is the system's bug, a FAIL
        // for the checker, not a broken log.
        let observed = RigEvent::Promoted {
            t: 9,
            node: "s".into(),
            seen: Some((Seen::Rarp, 1)),
        };
        assert_eq!(violation(vec![observed.clone(), kill(10)]), None);
        assert_eq!(violation(vec![kill(5), observed]), None);
        let reply = |frame_t| RigEvent::FirstReplyAfterKill {
            t: 9,
            node: "s".into(),
            frame_t,
        };
        assert_eq!(violation(vec![kill(5), reply(4)]), Some(("after-kill", 4)));
        let emitted = |count| RigEvent::EmittedAfterKill {
            t: 10,
            node: "s".into(),
            count,
        };
        // Capture-side tie: a frame at the kill instant is after it.
        assert_eq!(violation(vec![kill(5), reply(5), emitted(1)]), None);
        assert_eq!(
            violation(vec![kill(5), reply(5), emitted(0)]),
            Some(("reply-counted", 4))
        );
        assert_eq!(
            violation(vec![kill(5), reply(5)]),
            Some(("reply-counted", 4))
        );
        assert_eq!(
            violation(vec![kill(5), reply(5), reply(6)]),
            Some(("unique-per-key", 5))
        );
        // Without a kill of the primary there is nothing to be after.
        assert_eq!(violation(vec![promoted(4)]), None);
    }

    #[test]
    fn authority_change_trigger_and_cut_windows() {
        let l = log(
            3,
            vec![
                down(10, "primary-repl", Some(3)),
                down(20, "primary-up", None),
                fence(21),
                up(30, "primary-up"),
                down(40, "primary-up", None),
            ],
        );
        assert_eq!(
            l.authority_change("primary"),
            Some(Authority {
                t: 21,
                kind: AuthorityKind::Fence
            })
        );
        assert_eq!(l.authority_change("standby"), None);
        assert_eq!(l.kill_of("primary"), None);
        assert_eq!(l.triggered_fault(), Some((10, 3)));
        // A frame at the link-down stamp is cut; one at the link-up is not.
        let cut: Vec<bool> = [19, 20, 29, 30, 39, 40, 99]
            .iter()
            .map(|&t| l.cut_at("primary-up", t))
            .collect();
        assert_eq!(cut, [false, true, true, false, false, true, true]);
        assert!(!l.cut_at("standby-up", 50));
        assert!(l.cut_at("primary-repl", 10));
        // A frozen process with its links up is a fence run's fault too.
        let frozen = RigEvent::Freeze {
            t: 12,
            process: "primary-supervisor".into(),
            after_ack: Some(4),
        };
        let l = log(3, vec![frozen, down(20, "primary-up", None), fence(21)]);
        assert_eq!(l.triggered_fault(), Some((12, 4)));
        assert!(!l.cut_at("primary-up", 12));
    }
}
