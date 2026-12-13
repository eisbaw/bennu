//! Verdict v2 and the reason vocabulary (acceptance/FORMATS.md, "Verdict").
//! The verdict is derived from the reasons, never stored next to them: no
//! reasons is PASS; otherwise every reason has the same class, which is the
//! verdict.

use std::fmt;

use crate::text::{self, Doc, ParseError};

pub const MAGIC: &str = "remus-verdict";
pub const VERSION: u32 = 2;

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

    /// Process exit code of `remus-harness check`.
    pub fn exit_code(self) -> i32 {
        match self {
            Kind::Pass => 0,
            Kind::Fail => 1,
            Kind::Invalid => 2,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

macro_rules! reason_codes {
    ($($variant:ident = $s:literal, $kind:ident;)*) => {
        /// Stable reason codes. Renaming one is a format change.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Code { $($variant),* }

        impl Code {
            pub const ALL: &'static [Code] = &[$(Code::$variant),*];

            pub fn as_str(self) -> &'static str {
                match self { $(Code::$variant => $s),* }
            }

            pub fn kind(self) -> Kind {
                match self { $(Code::$variant => Kind::$kind),* }
            }
        }
    };
}

reason_codes! {
    // INVALID: a precondition failed, so the run proves nothing.
    BadEvidence = "bad-evidence", Invalid;
    ClientLogInconsistent = "client-log-inconsistent", Invalid;
    RigLogInconsistent = "rig-log-inconsistent", Invalid;
    NonceMismatch = "nonce-mismatch", Invalid;
    ClientLogIncomplete = "client-log-incomplete", Invalid;
    ClientConnectFailed = "client-connect-failed", Invalid;
    NoKill = "no-kill", Invalid;
    KillIncomplete = "kill-incomplete", Invalid;
    KillTriggerMismatch = "kill-trigger-mismatch", Invalid;
    TooFewAcksBeforeKill = "too-few-acks-before-kill", Invalid;
    ClientIdleAfterKill = "client-idle-after-kill", Invalid;
    NoCaptureEvidence = "no-capture-evidence", Invalid;
    AckBeforeReplyFrame = "ack-before-reply-frame", Invalid;
    CaptureTooEarly = "capture-too-early", Invalid;
    PrimaryEmittedAfterKill = "primary-emitted-after-kill", Invalid;
    NoQueryEvidence = "no-query-evidence", Invalid;
    QueryWrongNode = "query-wrong-node", Invalid;
    QueryTooEarly = "query-too-early", Invalid;
    CrashPointNotReached = "crash-point-not-reached", Invalid;
    // FAIL: preconditions held and the system broke a rule.
    ConnectionReset = "connection-reset", Fail;
    ConnectionClosed = "connection-closed", Fail;
    ReplyTimeout = "reply-timeout", Fail;
    ProtocolError = "protocol-error", Fail;
    ConnectionError = "connection-error", Fail;
    PromotedBeforeKill = "promoted-before-kill", Fail;
    TwoEmitters = "two-emitters", Fail;
    OutcomeMismatch = "outcome-mismatch", Fail;
    NoPromotedNode = "no-promoted-node", Fail;
    MultiplePromotedNodes = "multiple-promoted-nodes", Fail;
    QueryFailed = "query-failed", Fail;
    MissingId = "missing-id", Fail;
    ChecksumMismatch = "checksum-mismatch", Fail;
    ReplyNotViaPromoted = "reply-not-via-promoted", Fail;
    UnpromotedNodeEmitted = "unpromoted-node-emitted", Fail;
}

impl Code {
    pub fn parse(s: &str) -> Option<Code> {
        Code::ALL.iter().copied().find(|c| c.as_str() == s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    pub code: Code,
    /// Human-readable specifics, e.g. the missing ID. May be empty.
    pub detail: String,
}

impl Reason {
    pub fn new(code: Code, detail: impl Into<String>) -> Self {
        Reason {
            code,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// All of one class; see [`Verdict::new`].
    reasons: Vec<Reason>,
    /// Acknowledgements in the client log.
    pub acks: u64,
    /// Acknowledgements logged strictly before the kill (0 without a kill).
    pub acks_before_kill: u64,
    /// First acknowledgement after the kill minus the kill time.
    pub failover_latency_ns: Option<u64>,
}

impl Verdict {
    /// Panics if reasons of different classes are mixed: that is a checker
    /// bug, never an input condition.
    pub fn new(
        reasons: Vec<Reason>,
        acks: u64,
        acks_before_kill: u64,
        failover_latency_ns: Option<u64>,
    ) -> Self {
        if let Some(first) = reasons.first() {
            assert!(
                reasons.iter().all(|r| r.code.kind() == first.code.kind()),
                "checker bug: mixed reason classes {reasons:?}"
            );
        }
        Verdict {
            reasons,
            acks,
            acks_before_kill,
            failover_latency_ns,
        }
    }

    pub fn kind(&self) -> Kind {
        self.reasons.first().map_or(Kind::Pass, |r| r.code.kind())
    }

    pub fn reasons(&self) -> &[Reason] {
        &self.reasons
    }

    pub fn render(&self) -> String {
        let mut s = format!("{MAGIC} {VERSION}\nverdict {}\n", self.kind());
        for r in &self.reasons {
            if r.detail.is_empty() {
                s.push_str(&format!("reason {}\n", r.code.as_str()));
            } else {
                s.push_str(&format!(
                    "reason {} {}\n",
                    r.code.as_str(),
                    text::one_line(&r.detail)
                ));
            }
        }
        s.push_str(&format!(
            "acks {}\nacks-before-kill {}\n",
            self.acks, self.acks_before_kill
        ));
        match self.failover_latency_ns {
            Some(ns) => s.push_str(&format!("failover-latency-ns {ns}\n")),
            None => s.push_str("failover-latency-ns none\n"),
        }
        s
    }

    pub fn parse(text: &str, file: &str) -> Result<Self, ParseError> {
        let mut doc = Doc::new(text, file, MAGIC, VERSION)?;
        let (vno, stated) = doc.keyed("verdict")?;
        let mut reasons = Vec::new();
        while doc.peek().is_some_and(|l| l.starts_with("reason ")) {
            let (no, r) = doc.keyed("reason")?;
            let (code, detail) = r.split_once(' ').unwrap_or((r, ""));
            let code = Code::parse(code)
                .ok_or_else(|| doc.err(no, format!("unknown reason code '{code}'")))?;
            if reasons
                .first()
                .is_some_and(|f: &Reason| f.code.kind() != code.kind())
            {
                return Err(doc.err(no, "reasons of different verdict classes"));
            }
            reasons.push(Reason::new(code, detail));
        }
        let derived = reasons.first().map_or(Kind::Pass, |r| r.code.kind());
        if stated != derived.as_str() {
            return Err(doc.err(
                vno,
                format!("verdict '{stated}' but the reasons give {derived}"),
            ));
        }
        let mut num = |key: &str| -> Result<u64, ParseError> {
            let (no, v) = doc.keyed(key)?;
            text::parse_u64(v).map_err(|e| doc.err(no, e))
        };
        let acks = num("acks")?;
        let acks_before_kill = num("acks-before-kill")?;
        let (no, lat) = doc.keyed("failover-latency-ns")?;
        let failover_latency_ns = match lat {
            "none" => None,
            v => Some(text::parse_u64(v).map_err(|e| doc.err(no, e))?),
        };
        if let Some((no, _)) = doc.next_line() {
            return Err(doc.err(no, "line after 'failover-latency-ns'"));
        }
        Ok(Verdict::new(
            reasons,
            acks,
            acks_before_kill,
            failover_latency_ns,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_class_round_trips() {
        for v in [
            Verdict::new(vec![], 10, 5, Some(1234)),
            Verdict::new(
                vec![
                    Reason::new(Code::MissingId, "0000000000000001:5"),
                    Reason::new(Code::ConnectionReset, ""),
                ],
                10,
                5,
                None,
            ),
            Verdict::new(vec![Reason::new(Code::NoKill, "")], 3, 0, None),
        ] {
            assert_eq!(Verdict::parse(&v.render(), "v").unwrap(), v);
        }
    }

    #[test]
    fn codes_are_unique_and_parse() {
        for c in Code::ALL {
            assert_eq!(Code::parse(c.as_str()), Some(*c));
            assert_eq!(
                Code::ALL
                    .iter()
                    .filter(|d| d.as_str() == c.as_str())
                    .count(),
                1
            );
        }
    }

    #[test]
    fn stated_verdict_must_match_reasons() {
        let pass = Verdict::new(vec![], 1, 1, None).render();
        let lie = pass.replace("verdict PASS", "verdict FAIL");
        assert!(
            Verdict::parse(&lie, "v")
                .unwrap_err()
                .msg
                .contains("the reasons give PASS")
        );
        let mixed = "remus-verdict 2\nverdict FAIL\nreason missing-id x\nreason no-kill\nacks 0\nacks-before-kill 0\nfailover-latency-ns none\n";
        assert!(
            Verdict::parse(mixed, "v")
                .unwrap_err()
                .msg
                .contains("different verdict classes")
        );
    }
}
