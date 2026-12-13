//! Rig log v2 (acceptance/FORMATS.md, "Rig log"): timestamped facts the
//! rig observed. The rig appends and flushes one line per event, stamped
//! with the time it writes the line, so stamps never decrease.

use std::collections::BTreeSet;

use crate::text::{self, CLOCK, Doc, ParseError, Violation};

pub const MAGIC: &str = "remus-rig-log";
pub const VERSION: u32 = 2;
/// Header lines before the first event; event i is on line HEADER_LINES + 1 + i.
pub const HEADER_LINES: usize = 2;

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
    LinkDown {
        t: u64,
        link: String,
    },
    LinkUp {
        t: u64,
        link: String,
    },
    /// The node was promoted to serve the guest.
    Promoted {
        t: u64,
        node: String,
    },
    /// Switch capture summary: guest frames the node's links emitted after
    /// the kill, counted at the node side of the cut, up to `t`.
    EmittedAfterKill {
        t: u64,
        node: String,
        count: u64,
    },
    /// Switch capture summary: the node whose uplink carried the first
    /// reply to the client after the kill, and that frame's time.
    FirstReplyAfterKill {
        t: u64,
        node: String,
        frame_t: u64,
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
            | RigEvent::LinkDown { t, .. }
            | RigEvent::LinkUp { t, .. }
            | RigEvent::Promoted { t, .. }
            | RigEvent::EmittedAfterKill { t, .. }
            | RigEvent::FirstReplyAfterKill { t, .. }
            | RigEvent::Note { t, .. } => *t,
        }
    }

    /// The event as one newline-terminated line.
    pub fn line(&self) -> String {
        match self {
            RigEvent::Kill {
                t,
                node,
                after_ack: None,
            } => format!("{t} kill {node}\n"),
            RigEvent::Kill {
                t,
                node,
                after_ack: Some(seq),
            } => format!("{t} kill {node} after-ack {seq}\n"),
            RigEvent::Dead { t, node } => format!("{t} dead {node}\n"),
            RigEvent::LinkDown { t, link } => format!("{t} link-down {link}\n"),
            RigEvent::LinkUp { t, link } => format!("{t} link-up {link}\n"),
            RigEvent::Promoted { t, node } => format!("{t} promoted {node}\n"),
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
            RigEvent::Promoted { node, .. } => Some(("promoted", node)),
            RigEvent::EmittedAfterKill { node, .. } => Some(("emitted-after-kill", node)),
            RigEvent::FirstReplyAfterKill { .. } => Some(("first-reply-after-kill", "")),
            RigEvent::LinkDown { .. } | RigEvent::LinkUp { .. } | RigEvent::Note { .. } => None,
        }
    }
}

/// The two header lines a rig writes before appending events.
pub fn header() -> String {
    format!("{MAGIC} {VERSION}\nclock {CLOCK}\n")
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RigLog {
    pub events: Vec<RigEvent>,
}

impl RigLog {
    pub fn render(&self) -> String {
        let mut s = header();
        for e in &self.events {
            s.push_str(&e.line());
        }
        s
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

    /// The first broken consistency rule (acceptance/FORMATS.md, "Rig log
    /// rules"), if any. `primary` is the manifest's primary: events that
    /// describe the time after its kill must not precede it.
    pub fn first_violation(&self, primary: &str) -> Option<Violation> {
        let kill_t = self.kill_of(primary).map(|k| k.0);
        let mut last_t = 0;
        let mut seen = BTreeSet::new();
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
            let Some(kill_t) = kill_t else { continue };
            let when = match e {
                RigEvent::Dead { node, t } if node == primary => Some(*t),
                RigEvent::Promoted { t, .. } | RigEvent::EmittedAfterKill { t, .. } => Some(*t),
                RigEvent::FirstReplyAfterKill { frame_t, .. } => Some(*frame_t),
                _ => None,
            };
            if let Some(w) = when.filter(|w| *w < kill_t) {
                return v(
                    "after-kill",
                    format!(
                        "{} at {w} is before the kill at {kill_t}",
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
        let mut doc = Doc::new(text, file, MAGIC, VERSION)?;
        let (no, clock) = doc.keyed("clock")?;
        if clock != CLOCK {
            return Err(doc.err(
                no,
                format!("unsupported clock '{clock}' (only '{CLOCK}' is defined)"),
            ));
        }
        let mut events = Vec::new();
        while let Some((no, line)) = doc.next_line() {
            events.push(parse_event(line).map_err(|e| doc.err(no, e))?);
        }
        Ok(RigLog { events })
    }
}

fn parse_event(line: &str) -> Result<RigEvent, String> {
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
    let fields = |n: usize, usage: &str| -> Result<Vec<&str>, String> {
        text::tokens(args, n, false)
            .ok_or_else(|| format!("'{kind}' takes {usage}, found '{args}'"))
    };
    let one_name = || -> Result<String, String> { text::parse_name(fields(1, "one name")?[0]) };
    match kind {
        "kill" => match text::tokens(args, 3, false) {
            Some(p) if p[1] == "after-ack" => Ok(RigEvent::Kill {
                t,
                node: text::parse_name(p[0])?,
                after_ack: Some(text::parse_u64(p[2])?),
            }),
            _ => Ok(RigEvent::Kill {
                t,
                node: text::parse_name(fields(1, "<node> [after-ack <seq>]")?[0])?,
                after_ack: None,
            }),
        },
        "dead" => Ok(RigEvent::Dead {
            t,
            node: one_name()?,
        }),
        "link-down" => Ok(RigEvent::LinkDown {
            t,
            link: one_name()?,
        }),
        "link-up" => Ok(RigEvent::LinkUp {
            t,
            link: one_name()?,
        }),
        "promoted" => Ok(RigEvent::Promoted {
            t,
            node: one_name()?,
        }),
        "first-reply-after-kill" => {
            let p = fields(2, "<node> <frame-t>")?;
            Ok(RigEvent::FirstReplyAfterKill {
                t,
                node: text::parse_name(p[0])?,
                frame_t: text::parse_u64(p[1])?,
            })
        }
        "emitted-after-kill" => {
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

    #[test]
    fn every_event_round_trips() {
        let n = || "primary".to_string();
        let log = RigLog {
            events: vec![
                RigEvent::LinkDown {
                    t: 1,
                    link: "primary-up".into(),
                },
                kill(2),
                RigEvent::Kill {
                    t: 2,
                    node: "other".into(),
                    after_ack: None,
                },
                RigEvent::Dead { t: 3, node: n() },
                RigEvent::LinkUp {
                    t: 4,
                    link: "primary-up".into(),
                },
                RigEvent::Promoted {
                    t: 5,
                    node: "standby".into(),
                },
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
            ],
        };
        assert_eq!(RigLog::parse(&log.render(), "r").unwrap(), log);
        assert_eq!(log.first_violation("primary"), None);
    }

    #[test]
    fn rejects_unknown_and_malformed_events() {
        let e = |tail: &str| RigLog::parse(&format!("{}{tail}", header()), "r").unwrap_err();
        assert!(
            e("1 reboot primary\n")
                .msg
                .contains("unknown rig event 'reboot'")
        );
        assert!(
            e("1 pid-gone primary\n")
                .msg
                .contains("unknown rig event 'pid-gone'")
        );
        assert!(e("1 kill\n").msg.contains("takes <node>"));
        assert!(e("1 kill a b\n").msg.contains("takes <node>"));
        assert!(e("1 kill a after-ack x\n").msg.contains("unsigned"));
        assert!(
            e("1 first-reply-after-kill s\n")
                .msg
                .contains("<node> <frame-t>")
        );
        assert!(
            e("1 emitted-after-kill primary\n")
                .msg
                .contains("<node> <count>")
        );
        assert_eq!(e("1 kill p\n2 kill P\n").line, 4);
    }

    fn violation(events: Vec<RigEvent>) -> Option<(&'static str, usize)> {
        RigLog { events }
            .first_violation("primary")
            .map(|v| (v.rule, v.line))
    }

    #[test]
    fn consistency_rules() {
        let promoted = |t| RigEvent::Promoted {
            t,
            node: "s".into(),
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
            violation(vec![kill(5), kill(6)]),
            Some(("unique-per-key", 4))
        );
        assert_eq!(
            violation(vec![kill(5), promoted(6), promoted(7)]),
            Some(("unique-per-key", 5))
        );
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
}
