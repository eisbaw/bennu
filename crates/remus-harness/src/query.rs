//! Query result v1 (acceptance/FORMATS.md, "Query result"): what the
//! promoted node said it holds, saved so the checker is a pure function of
//! files and a run can be re-judged from its artifact directory.

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use remus_wire::{Frame, RecordSummary, TxnId};

use crate::text::{self, Doc, ParseError};

pub const MAGIC: &str = "remus-query";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryOutcome {
    /// Every record the node reported, in its order, any nonce.
    Records(Vec<RecordSummary>),
    /// The query did not complete (connect, IO or protocol error).
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryResult {
    /// The node the query was sent to.
    pub node: String,
    pub outcome: QueryOutcome,
}

impl QueryResult {
    pub fn render(&self) -> String {
        let mut s = format!("{MAGIC} {VERSION}\nnode {}\n", self.node);
        match &self.outcome {
            QueryOutcome::Records(rs) => {
                for r in rs {
                    s.push_str(&format!(
                        "record {} {} {}\n",
                        text::fmt_nonce(r.id.nonce),
                        r.id.seq,
                        text::fmt_checksum(r.checksum)
                    ));
                }
                s.push_str(&format!("end {}\n", rs.len()));
            }
            QueryOutcome::Error(e) => s.push_str(&format!("error {}\n", text::one_line(e))),
        }
        s
    }

    pub fn parse(text: &str, file: &str) -> Result<Self, ParseError> {
        let mut doc = Doc::new(text, file, MAGIC, VERSION)?;
        let (no, node) = doc.keyed("node")?;
        let node = text::parse_name(node).map_err(|e| doc.err(no, e))?;
        if doc.peek().is_some_and(|l| l.starts_with("error ")) {
            let (_, e) = doc.keyed("error")?;
            if let Some((no, _)) = doc.next_line() {
                return Err(doc.err(no, "line after 'error'"));
            }
            return Ok(QueryResult {
                node,
                outcome: QueryOutcome::Error(e.to_string()),
            });
        }
        let mut records = Vec::new();
        loop {
            let Some((no, line)) = doc.next_line() else {
                let end = text.lines().count();
                return Err(doc.err(end, "missing 'end <count>' line (truncated?)"));
            };
            if let Some(p) = text::tokens(line, 4, false).filter(|p| p[0] == "record") {
                let id = TxnId {
                    nonce: text::parse_nonce(p[1]).map_err(|e| doc.err(no, e))?,
                    seq: text::parse_u64(p[2]).map_err(|e| doc.err(no, e))?,
                };
                let checksum = text::parse_checksum(p[3]).map_err(|e| doc.err(no, e))?;
                records.push(RecordSummary { id, checksum });
            } else if let Some(p) = text::tokens(line, 2, false).filter(|p| p[0] == "end") {
                let count = text::parse_u64(p[1]).map_err(|e| doc.err(no, e))?;
                if count != records.len() as u64 {
                    return Err(doc.err(
                        no,
                        format!("end says {count} records, file has {}", records.len()),
                    ));
                }
                if let Some((no, _)) = doc.next_line() {
                    return Err(doc.err(no, "line after 'end'"));
                }
                return Ok(QueryResult {
                    node,
                    outcome: QueryOutcome::Records(records),
                });
            } else {
                return Err(doc.err(
                    no,
                    format!("expected 'record ...' or 'end <count>', found '{line}'"),
                ));
            }
        }
    }
}

/// Ask the server at `addr` for every record it holds. Never panics on a
/// misbehaving server: every failure becomes [`QueryOutcome::Error`].
pub fn query(addr: &str, node: &str, timeout: Duration) -> QueryResult {
    QueryResult {
        node: node.to_string(),
        outcome: match query_records(addr, timeout) {
            Ok(rs) => QueryOutcome::Records(rs),
            Err(e) => QueryOutcome::Error(e),
        },
    }
}

fn query_records(addr: &str, timeout: Duration) -> Result<Vec<RecordSummary>, String> {
    let sock = addr
        .to_socket_addrs()
        .map_err(|e| format!("resolve {addr}: {e}"))?
        .next()
        .ok_or_else(|| format!("resolve {addr}: no address"))?;
    let mut s =
        TcpStream::connect_timeout(&sock, timeout).map_err(|e| format!("connect {addr}: {e}"))?;
    let io_err = |e: io::Error| format!("{addr}: {e}");
    s.set_read_timeout(Some(timeout)).map_err(io_err)?;
    s.set_write_timeout(Some(timeout)).map_err(io_err)?;
    remus_wire::write_frame(&mut s, &Frame::Query)
        .map_err(|e| format!("{addr}: send QUERY: {e}"))?;
    match remus_wire::read_frame(&mut s) {
        Ok(Some(Frame::Records(rs))) => Ok(rs),
        Ok(Some(Frame::Error(m))) => Err(format!("{addr}: server refused QUERY: {m}")),
        Ok(Some(other)) => Err(format!("{addr}: unexpected reply to QUERY: {other:?}")),
        Ok(None) => Err(format!("{addr}: closed before replying to QUERY")),
        Err(e) => Err(format!("{addr}: reading QUERY reply: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_outcomes_round_trip() {
        let rs = QueryResult {
            node: "standby".into(),
            outcome: QueryOutcome::Records(vec![
                RecordSummary {
                    id: TxnId { nonce: 1, seq: 1 },
                    checksum: 9,
                },
                RecordSummary {
                    id: TxnId { nonce: 2, seq: 1 },
                    checksum: 8,
                },
            ]),
        };
        assert_eq!(QueryResult::parse(&rs.render(), "q").unwrap(), rs);
        let empty = QueryResult {
            node: "standby".into(),
            outcome: QueryOutcome::Records(vec![]),
        };
        assert_eq!(QueryResult::parse(&empty.render(), "q").unwrap(), empty);
        let err = QueryResult {
            node: "standby".into(),
            outcome: QueryOutcome::Error("connect 10.0.0.2:7000: refused".into()),
        };
        assert_eq!(QueryResult::parse(&err.render(), "q").unwrap(), err);
    }

    #[test]
    fn truncation_and_count_mismatch_are_rejected() {
        let head = format!("{MAGIC} {VERSION}\nnode s\n");
        let rec = "record 0000000000000001 1 00000009\n";
        let e = |tail: &str| {
            QueryResult::parse(&format!("{head}{tail}"), "q")
                .unwrap_err()
                .msg
        };
        assert!(e(rec).contains("missing 'end"));
        assert!(e(&format!("{rec}end 2\n")).contains("end says 2"));
        assert!(e(&format!("end 0\n{rec}")).contains("after 'end'"));
    }
}
