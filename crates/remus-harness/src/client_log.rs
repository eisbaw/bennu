//! Client log v2 (acceptance/FORMATS.md, "Client log"). The client appends
//! one line per event and flushes it, so the rig can tail the log to trigger
//! faults on the k-th acknowledgement.

use crate::text::{self, CLOCK, Doc, ParseError, Violation};

pub const MAGIC: &str = "remus-client-log";
pub const VERSION: u32 = 2;
/// Header lines before the first event; event i is on line HEADER_LINES + 1 + i.
pub const HEADER_LINES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientLogHeader {
    pub nonce: u64,
    /// Server address as given to the client; informational.
    pub server: String,
    /// Transactions the client was asked to send (seq 1..=count).
    pub count: u64,
    /// The client settings that, with the nonce, regenerate every payload
    /// ([`crate::client::payload`]) and explain the run's timing.
    pub payload_bytes: u64,
    pub interval_ns: u64,
    pub reply_timeout_ns: u64,
}

/// Why the client stopped. It never reconnects, so anything but `Done`
/// ends the run's only connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// Sent and got ACKs for every requested transaction.
    Done,
    /// Could not establish the connection at all.
    ConnectFailed,
    /// The peer reset the connection.
    Reset,
    /// The peer closed the connection.
    Closed,
    /// No reply within the reply timeout.
    Timeout,
    /// Malformed frame, ERROR frame, or an ACK that does not match the TXN.
    Protocol,
    /// Any other IO error.
    Io,
}

impl EndReason {
    pub const ALL: [EndReason; 7] = [
        EndReason::Done,
        EndReason::ConnectFailed,
        EndReason::Reset,
        EndReason::Closed,
        EndReason::Timeout,
        EndReason::Protocol,
        EndReason::Io,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            EndReason::Done => "done",
            EndReason::ConnectFailed => "connect-failed",
            EndReason::Reset => "reset",
            EndReason::Closed => "closed",
            EndReason::Timeout => "timeout",
            EndReason::Protocol => "protocol",
            EndReason::Io => "io",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    Connect {
        t: u64,
    },
    Send {
        t: u64,
        seq: u64,
        checksum: u32,
    },
    Ack {
        t: u64,
        seq: u64,
        checksum: u32,
    },
    End {
        t: u64,
        reason: EndReason,
        detail: String,
    },
}

impl ClientEvent {
    pub fn t(&self) -> u64 {
        match self {
            ClientEvent::Connect { t }
            | ClientEvent::Send { t, .. }
            | ClientEvent::Ack { t, .. }
            | ClientEvent::End { t, .. } => *t,
        }
    }

    /// The event as one newline-terminated line.
    pub fn line(&self) -> String {
        match self {
            ClientEvent::Connect { t } => format!("{t} connect\n"),
            ClientEvent::Send { t, seq, checksum } => {
                format!("{t} send {seq} {}\n", text::fmt_checksum(*checksum))
            }
            ClientEvent::Ack { t, seq, checksum } => {
                format!("{t} ack {seq} {}\n", text::fmt_checksum(*checksum))
            }
            ClientEvent::End { t, reason, detail } if detail.is_empty() => {
                format!("{t} end {}\n", reason.as_str())
            }
            ClientEvent::End { t, reason, detail } => {
                format!("{t} end {} {}\n", reason.as_str(), text::one_line(detail))
            }
        }
    }
}

impl ClientLogHeader {
    pub fn render(&self) -> String {
        format!(
            "{MAGIC} {VERSION}\nclock {CLOCK}\nnonce {}\nserver {}\ncount {}\npayload-bytes {}\ninterval-ns {}\nreply-timeout-ns {}\n",
            text::fmt_nonce(self.nonce),
            text::one_line(&self.server),
            self.count,
            self.payload_bytes,
            self.interval_ns,
            self.reply_timeout_ns
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientLog {
    pub header: ClientLogHeader,
    pub events: Vec<ClientEvent>,
}

impl ClientLog {
    pub fn render(&self) -> String {
        let mut s = self.header.render();
        for e in &self.events {
            s.push_str(&e.line());
        }
        s
    }

    /// The final `end` event, if the client got to write it.
    pub fn end(&self) -> Option<(u64, EndReason, &str)> {
        match self.events.last() {
            Some(ClientEvent::End { t, reason, detail }) => Some((*t, *reason, detail)),
            _ => None,
        }
    }

    /// Acknowledged transactions in log order: (t, seq, checksum).
    pub fn acks(&self) -> impl Iterator<Item = (u64, u64, u32)> + '_ {
        self.events.iter().filter_map(|e| match e {
            ClientEvent::Ack { t, seq, checksum } => Some((*t, *seq, *checksum)),
            _ => None,
        })
    }

    /// The first broken consistency rule (acceptance/FORMATS.md, "Client
    /// log rules"), if any. A log that breaks one was not written by an
    /// honest client, so nothing else in it can be trusted.
    pub fn first_violation(&self) -> Option<Violation> {
        let mut last_t = 0;
        let mut next_send = 1;
        let mut open: Option<(u64, u32)> = None;
        let mut acked = 0;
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
            match e {
                ClientEvent::Connect { .. } if i != 0 => {
                    return v(
                        "connect-first",
                        "a second connect: the client never reconnects".into(),
                    );
                }
                ClientEvent::End {
                    reason: EndReason::ConnectFailed,
                    ..
                } if i != 0 => {
                    return v("connect-first", "connect-failed after other events".into());
                }
                ClientEvent::Connect { .. }
                | ClientEvent::End {
                    reason: EndReason::ConnectFailed,
                    ..
                } => {}
                _ if i == 0 => {
                    return v("connect-first", "the first event is not connect".into());
                }
                ClientEvent::Send { seq, checksum, .. } => {
                    if let Some((s, _)) = open {
                        return v(
                            "one-in-flight",
                            format!("send {seq} while send {s} has no ack"),
                        );
                    }
                    if *seq != next_send || *seq > self.header.count {
                        return v(
                            "send-seq",
                            format!(
                                "send {seq}, expected {next_send} of count {}",
                                self.header.count
                            ),
                        );
                    }
                    open = Some((*seq, *checksum));
                    next_send += 1;
                }
                ClientEvent::Ack { seq, checksum, .. } => match open.take() {
                    None => {
                        return v(
                            "ack-matches-send",
                            format!("ack {seq} without an unacknowledged send"),
                        );
                    }
                    Some((s, c)) if (s, c) != (*seq, *checksum) => {
                        return v(
                            "ack-matches-send",
                            format!("ack {seq} {checksum:08x} does not match send {s} {c:08x}"),
                        );
                    }
                    Some(_) => acked += 1,
                },
                ClientEvent::End {
                    reason: EndReason::Done,
                    ..
                } if acked != self.header.count => {
                    return v(
                        "done-all-acked",
                        format!("end done after {acked} acks of count {}", self.header.count),
                    );
                }
                ClientEvent::End { .. } => {}
            }
        }
        None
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
        let (no, nonce) = doc.keyed("nonce")?;
        let nonce = text::parse_nonce(nonce).map_err(|e| doc.err(no, e))?;
        let (_, server) = doc.keyed("server")?;
        let mut num = |key: &str| -> Result<u64, ParseError> {
            let (no, v) = doc.keyed(key)?;
            text::parse_u64(v).map_err(|e| doc.err(no, e))
        };
        let header = ClientLogHeader {
            nonce,
            server: server.to_string(),
            count: num("count")?,
            payload_bytes: num("payload-bytes")?,
            interval_ns: num("interval-ns")?,
            reply_timeout_ns: num("reply-timeout-ns")?,
        };
        let mut events = Vec::new();
        while let Some((no, line)) = doc.next_line() {
            if matches!(events.last(), Some(ClientEvent::End { .. })) {
                return Err(doc.err(no, "line after 'end'"));
            }
            events.push(parse_event(line).map_err(|e| doc.err(no, e))?);
        }
        Ok(ClientLog { header, events })
    }
}

fn parse_event(line: &str) -> Result<ClientEvent, String> {
    let (t, rest) = line
        .split_once(' ')
        .ok_or_else(|| format!("expected '<t_ns> <event> ...', found '{line}'"))?;
    let t = text::parse_u64(t).map_err(|e| format!("timestamp: {e}"))?;
    let (kind, args) = rest.split_once(' ').unwrap_or((rest, ""));
    let seq_crc = || -> Result<(u64, u32), String> {
        let p = text::tokens(args, 2, false)
            .ok_or_else(|| format!("'{kind}' takes <seq> <checksum>, found '{args}'"))?;
        Ok((text::parse_u64(p[0])?, text::parse_checksum(p[1])?))
    };
    match kind {
        "connect" if args.is_empty() => Ok(ClientEvent::Connect { t }),
        "send" => seq_crc().map(|(seq, checksum)| ClientEvent::Send { t, seq, checksum }),
        "ack" => seq_crc().map(|(seq, checksum)| ClientEvent::Ack { t, seq, checksum }),
        "end" => {
            let (reason, detail) = args.split_once(' ').unwrap_or((args, ""));
            let reason =
                EndReason::parse(reason).ok_or_else(|| format!("unknown end reason '{reason}'"))?;
            Ok(ClientEvent::End {
                t,
                reason,
                detail: detail.to_string(),
            })
        }
        _ => Err(format!("unknown client event '{rest}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> ClientLog {
        ClientLog {
            header: ClientLogHeader {
                nonce: 0xfeed,
                server: "10.0.0.2:7000".into(),
                count: 2,
                payload_bytes: 64,
                interval_ns: 10_000_000,
                reply_timeout_ns: 1_000_000_000,
            },
            events: vec![
                ClientEvent::Connect { t: 10 },
                ClientEvent::Send {
                    t: 11,
                    seq: 1,
                    checksum: 0xabc,
                },
                ClientEvent::Ack {
                    t: 12,
                    seq: 1,
                    checksum: 0xabc,
                },
                ClientEvent::End {
                    t: 13,
                    reason: EndReason::Reset,
                    detail: "Connection reset by peer (os error 104)".into(),
                },
            ],
        }
    }

    #[test]
    fn round_trips() {
        let log = sample();
        let text = log.render();
        assert_eq!(ClientLog::parse(&text, "c").unwrap(), log);
        assert!(text.ends_with("13 end reset Connection reset by peer (os error 104)\n"));
        for r in EndReason::ALL {
            assert_eq!(EndReason::parse(r.as_str()), Some(r));
        }
    }

    #[test]
    fn rejects_malformed_lines_with_line_numbers() {
        let base = sample().header.render();
        let e = |tail: &str| ClientLog::parse(&format!("{base}{tail}"), "c").unwrap_err();
        assert_eq!(e("1 frobnicate\n").line, HEADER_LINES + 1);
        assert!(e("1 ack 1\n").msg.contains("<seq> <checksum>"));
        assert!(e("x connect\n").msg.contains("timestamp"));
        assert!(e("1 end bogus\n").msg.contains("unknown end reason"));
        assert!(e("1 end done\n2 connect\n").msg.contains("after 'end'"));
        let bad_clock = base.replace("realtime", "monotonic");
        assert!(
            ClientLog::parse(&bad_clock, "c")
                .unwrap_err()
                .msg
                .contains("unsupported clock")
        );
    }

    #[test]
    fn detail_cannot_inject_a_line() {
        let mut log = sample();
        log.events.pop();
        log.events.push(ClientEvent::End {
            t: 5,
            reason: EndReason::Protocol,
            detail: "x\n6 ack 9 00000000".into(),
        });
        let parsed = ClientLog::parse(&log.render(), "c").unwrap();
        assert_eq!(parsed.acks().count(), 1);
    }

    /// Replace the events and report the first broken rule and its line.
    fn rule(lines: &str) -> Option<(&'static str, usize)> {
        let text = format!("{}{lines}", sample().header.render());
        let log = ClientLog::parse(&text, "c").unwrap();
        log.first_violation().map(|v| (v.rule, v.line))
    }

    #[test]
    fn consistency_rules_name_the_rule_and_line() {
        let l = |i: usize| HEADER_LINES + i;
        assert_eq!(
            rule("1 connect\n2 send 1 00000001\n3 ack 1 00000001\n4 end reset\n"),
            None
        );
        assert_eq!(rule("1 end connect-failed refused\n"), None);
        assert_eq!(rule("1 send 1 00000001\n"), Some(("connect-first", l(1))));
        assert_eq!(
            rule("1 connect\n2 connect\n"),
            Some(("connect-first", l(2)))
        );
        assert_eq!(
            rule("1 connect\n2 end connect-failed x\n"),
            Some(("connect-first", l(2)))
        );
        assert_eq!(
            rule("1 connect\n2 send 2 00000001\n"),
            Some(("send-seq", l(2)))
        );
        assert_eq!(
            rule(
                "1 connect\n2 send 1 00000001\n3 ack 1 00000001\n4 send 2 00000002\n5 ack 2 00000002\n6 send 3 00000003\n"
            ),
            Some(("send-seq", l(6)))
        );
        assert_eq!(
            rule("1 connect\n2 send 1 00000001\n3 send 2 00000002\n"),
            Some(("one-in-flight", l(3)))
        );
        assert_eq!(
            rule("1 connect\n2 ack 1 00000001\n"),
            Some(("ack-matches-send", l(2)))
        );
        assert_eq!(
            rule("1 connect\n2 send 1 00000001\n3 ack 1 00000001\n4 ack 1 00000001\n"),
            Some(("ack-matches-send", l(4)))
        );
        assert_eq!(
            rule("1 connect\n2 send 1 00000001\n3 ack 1 00000002\n"),
            Some(("ack-matches-send", l(3)))
        );
        assert_eq!(rule("5 connect\n4 end reset\n"), Some(("time-order", l(2))));
        assert_eq!(
            rule("1 connect\n2 send 1 00000001\n3 ack 1 00000001\n4 end done\n"),
            Some(("done-all-acked", l(4)))
        );
    }
}
