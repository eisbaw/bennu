//! Rig log v1 (acceptance/FORMATS.md, "Rig log"): timestamped facts the
//! rig observed. The rig appends and flushes one line per event.

use crate::text::{self, CLOCK, Doc, ParseError};

pub const MAGIC: &str = "remus-rig-log";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RigEvent {
    /// SIGKILL sent to the node's QEMU (or power pulled).
    Kill {
        t: u64,
        node: String,
    },
    /// The node's QEMU PID was observed gone.
    PidGone {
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
    /// From the switch capture: guest frames the node's links emitted after
    /// the kill. `t` is when the summary was taken.
    EmittedAfterKill {
        t: u64,
        node: String,
        count: u64,
    },
    /// From the switch capture: the node whose uplink carried the first
    /// reply to the client after the kill. `t` is that frame's time.
    FirstReplyAfterKill {
        t: u64,
        node: String,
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
            | RigEvent::PidGone { t, .. }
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
            RigEvent::Kill { t, node } => format!("{t} kill {node}\n"),
            RigEvent::PidGone { t, node } => format!("{t} pid-gone {node}\n"),
            RigEvent::LinkDown { t, link } => format!("{t} link-down {link}\n"),
            RigEvent::LinkUp { t, link } => format!("{t} link-up {link}\n"),
            RigEvent::Promoted { t, node } => format!("{t} promoted {node}\n"),
            RigEvent::EmittedAfterKill { t, node, count } => {
                format!("{t} emitted-after-kill {node} {count}\n")
            }
            RigEvent::FirstReplyAfterKill { t, node } => {
                format!("{t} first-reply-after-kill {node}\n")
            }
            RigEvent::Note { t, text } => format!("{t} note {}\n", text::one_line(text)),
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

    pub fn parse(text: &str, file: &str) -> Result<Self, ParseError> {
        let mut doc = Doc::new(text, file, MAGIC, VERSION)?;
        let (no, clock) = doc.keyed("clock")?;
        if clock != CLOCK {
            return Err(doc.err(
                no,
                format!("unsupported clock '{clock}' (v1 knows '{CLOCK}')"),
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
    let one_name = || -> Result<String, String> {
        let p = text::tokens(args, 1, false)
            .ok_or_else(|| format!("'{kind}' takes one name, found '{args}'"))?;
        text::parse_name(p[0])
    };
    match kind {
        "kill" => Ok(RigEvent::Kill {
            t,
            node: one_name()?,
        }),
        "pid-gone" => Ok(RigEvent::PidGone {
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
        "first-reply-after-kill" => Ok(RigEvent::FirstReplyAfterKill {
            t,
            node: one_name()?,
        }),
        "emitted-after-kill" => {
            let p = text::tokens(args, 2, false)
                .ok_or_else(|| format!("'{kind}' takes <node> <count>, found '{args}'"))?;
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

    #[test]
    fn every_event_round_trips() {
        let n = || "primary".to_string();
        let log = RigLog {
            events: vec![
                RigEvent::Kill { t: 1, node: n() },
                RigEvent::PidGone { t: 2, node: n() },
                RigEvent::LinkDown {
                    t: 3,
                    link: "primary-up".into(),
                },
                RigEvent::LinkUp {
                    t: 4,
                    link: "primary-up".into(),
                },
                RigEvent::Promoted {
                    t: 5,
                    node: "standby".into(),
                },
                RigEvent::EmittedAfterKill {
                    t: 6,
                    node: n(),
                    count: 0,
                },
                RigEvent::FirstReplyAfterKill {
                    t: 7,
                    node: "standby".into(),
                },
                RigEvent::Note {
                    t: 8,
                    text: "seed 42, netem 5ms".into(),
                },
            ],
        };
        assert_eq!(RigLog::parse(&log.render(), "r").unwrap(), log);
    }

    #[test]
    fn rejects_unknown_and_malformed_events() {
        let e = |tail: &str| RigLog::parse(&format!("{}{tail}", header()), "r").unwrap_err();
        assert!(
            e("1 reboot primary\n")
                .msg
                .contains("unknown rig event 'reboot'")
        );
        assert!(e("1 kill\n").msg.contains("takes one name"));
        assert!(e("1 kill a b\n").msg.contains("takes one name"));
        assert!(
            e("1 emitted-after-kill primary\n")
                .msg
                .contains("<node> <count>")
        );
        assert_eq!(e("1 kill p\n2 kill P\n").line, 4);
    }
}
