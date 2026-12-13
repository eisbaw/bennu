//! Exact ID comparison for a run without faults: the records a node holds
//! for the run's nonce must be exactly the transactions the client saw
//! acknowledged, with the acknowledged checksums. Stricter than the
//! checker's `missing-id` rule (FORMATS.md), which allows unacknowledged
//! records because an ACK may be lost in a failover; with no failover there
//! is no such excuse. Pure: IO lives in the binary.

use std::collections::{BTreeMap, BTreeSet};

use bennu_wire::{RecordSummary, TxnId};

use crate::client_log::ClientLog;
use crate::text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Difference {
    /// Acknowledged to the client, not held by the node.
    Missing(TxnId),
    /// Held for this nonce, never acknowledged to the client.
    Unacknowledged(TxnId),
    /// Held with another checksum than the one acknowledged.
    ChecksumMismatch { id: TxnId, acked: u32, held: u32 },
    /// Reported more than once by the node.
    Duplicate(TxnId),
}

impl Difference {
    /// One line: `<code> <id>[ <detail>]`.
    pub fn line(&self) -> String {
        match self {
            Difference::Missing(id) => format!("missing-id {id}"),
            Difference::Unacknowledged(id) => format!("unacknowledged-id {id}"),
            Difference::ChecksumMismatch { id, acked, held } => format!(
                "checksum-mismatch {id} acked {} held {}",
                text::fmt_checksum(*acked),
                text::fmt_checksum(*held)
            ),
            Difference::Duplicate(id) => format!("duplicate-id {id}"),
        }
    }
}

/// Every way `records` differs from the acknowledged IDs of `client`, in
/// seq order. Records of other nonces are ignored. Empty means equal.
pub fn compare(client: &ClientLog, records: &[RecordSummary]) -> Vec<Difference> {
    let nonce = client.header.nonce;
    let acked: BTreeMap<u64, u32> = client.acks().map(|(_, seq, c)| (seq, c)).collect();
    let mut held = BTreeMap::new();
    let mut dups = BTreeSet::new();
    for r in records.iter().filter(|r| r.id.nonce == nonce) {
        if held.insert(r.id.seq, r.checksum).is_some() {
            dups.insert(r.id.seq);
        }
    }
    let id = |seq| TxnId { nonce, seq };
    let seqs: BTreeSet<u64> = acked.keys().chain(held.keys()).copied().collect();
    let mut out = Vec::new();
    for seq in seqs {
        match (acked.get(&seq), held.get(&seq)) {
            (Some(_), None) => out.push(Difference::Missing(id(seq))),
            (None, Some(_)) => out.push(Difference::Unacknowledged(id(seq))),
            (Some(&a), Some(&h)) if a != h => out.push(Difference::ChecksumMismatch {
                id: id(seq),
                acked: a,
                held: h,
            }),
            _ => {}
        }
        if dups.contains(&seq) {
            out.push(Difference::Duplicate(id(seq)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_log::ClientLog;

    const NONCE: u64 = 0x0000_0000_c0ff_ee01;

    /// A client log that acknowledged seqs 1..=n with checksum 0x100 + seq.
    fn log(n: u64) -> ClientLog {
        let mut s = format!(
            "bennu-client-log 2\nclock realtime\nnonce {}\nserver 10.0.0.100:7000\n\
             count {n}\npayload-bytes 8\ninterval-ns 0\nreply-timeout-ns 1000\n1 connect\n",
            text::fmt_nonce(NONCE)
        );
        for seq in 1..=n {
            let c = text::fmt_checksum(0x100 + seq as u32);
            s.push_str(&format!(
                "{} send {seq} {c}\n{} ack {seq} {c}\n",
                2 * seq,
                2 * seq + 1
            ));
        }
        s.push_str(&format!("{} end done\n", 2 * n + 2));
        let l = ClientLog::parse(&s, "client.log").unwrap();
        assert!(l.first_violation().is_none());
        l
    }

    fn rec(nonce: u64, seq: u64, checksum: u32) -> RecordSummary {
        RecordSummary {
            id: TxnId { nonce, seq },
            checksum,
        }
    }

    fn honest(n: u64) -> Vec<RecordSummary> {
        (1..=n).map(|s| rec(NONCE, s, 0x100 + s as u32)).collect()
    }

    #[test]
    fn equal_sets_match_and_other_nonces_are_ignored() {
        let mut rs = honest(3);
        rs.push(rec(7, 1, 0));
        assert_eq!(compare(&log(3), &rs), vec![]);
        assert_eq!(compare(&log(0), &[rec(7, 1, 0)]), vec![]);
    }

    #[test]
    fn each_difference_is_named() {
        let id = |seq| TxnId { nonce: NONCE, seq };
        let mut rs = honest(3);
        rs.remove(1);
        assert_eq!(compare(&log(3), &rs), vec![Difference::Missing(id(2))]);
        assert_eq!(
            compare(&log(2), &honest(3)),
            vec![Difference::Unacknowledged(id(3))]
        );
        let mut rs = honest(2);
        rs[0].checksum = 0xdead;
        let d = compare(&log(2), &rs);
        assert_eq!(
            d,
            vec![Difference::ChecksumMismatch {
                id: id(1),
                acked: 0x101,
                held: 0xdead
            }]
        );
        assert_eq!(
            d[0].line(),
            "checksum-mismatch 00000000c0ffee01:1 acked 00000101 held 0000dead"
        );
        let mut rs = honest(2);
        rs.push(rs[1]);
        assert_eq!(compare(&log(2), &rs), vec![Difference::Duplicate(id(2))]);
        assert_eq!(
            compare(&log(2), &[]),
            vec![Difference::Missing(id(1)), Difference::Missing(id(2))]
        );
        assert_eq!(
            Difference::Missing(id(2)).line(),
            "missing-id 00000000c0ffee01:2"
        );
    }
}
