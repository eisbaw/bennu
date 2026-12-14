//! Named crash points (acceptance/FORMATS.md, "Rig manifest"): where a
//! test-only hook in the supervisor or the receiver parks the process so
//! the rig can kill the primary exactly there. Pure: names, the `held`
//! line both processes print, and `acceptance/crashpoint.expected`.
//!
//! A hook is given on the command line (`--crash-point <name>`) and armed
//! by the stdin line [`ARM`]; the first cut after arming that reaches the
//! point prints [`held_line`] and parks until killed. Before it is armed
//! the hook does nothing, so the seed and the client's first K
//! transactions run as in any journey.

use crate::rig::Result;

/// The stdin line that arms a crash-point hook.
pub const ARM: &str = "crash-point";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPoint {
    /// Supervisor: `x-bennu-cut` of epoch E returned, guest still stopped.
    MidCut,
    /// Supervisor: half of batch E sent.
    MidTransfer,
    /// Receiver: batch E committed, its ACK not sent (nor applied).
    AfterCommit,
    /// Supervisor: ACK of E received, epoch E not released.
    AfterAck,
    /// Receiver: batch E committed and ACKed, half of its pages written.
    MidApply,
    /// Planted, receiver: the ACK of E sent before its redo record was
    /// written (a bug: nothing of E survives the kill).
    AckBeforeCommit,
    /// Receiver (PoC-F): pages of epoch E pre-shipped and staged, batch E
    /// not received.
    MidPreship,
}

/// Which process holds the hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Supervisor,
    Receiver,
}

impl CrashPoint {
    pub const ALL: [CrashPoint; 7] = [
        CrashPoint::MidCut,
        CrashPoint::MidTransfer,
        CrashPoint::AfterCommit,
        CrashPoint::AfterAck,
        CrashPoint::MidApply,
        CrashPoint::AckBeforeCommit,
        CrashPoint::MidPreship,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CrashPoint::MidCut => "mid-cut",
            CrashPoint::MidTransfer => "mid-transfer",
            CrashPoint::AfterCommit => "after-commit",
            CrashPoint::AfterAck => "after-ack",
            CrashPoint::MidApply => "mid-apply",
            CrashPoint::AckBeforeCommit => "ack-before-commit",
            CrashPoint::MidPreship => "mid-preship",
        }
    }

    /// Receiver points held after the ACK of E left: the supervisor
    /// releases E while the point is held.
    pub fn acked_when_held(self) -> bool {
        matches!(self, CrashPoint::MidApply | CrashPoint::AckBeforeCommit)
    }

    /// A point that exists only through a planted bug.
    pub fn planted(self) -> bool {
        self == CrashPoint::AckBeforeCommit
    }

    pub fn parse(s: &str) -> Result<CrashPoint> {
        Self::ALL
            .into_iter()
            .find(|p| p.name() == s)
            .ok_or_else(|| {
                let known: Vec<&str> = Self::ALL.iter().map(|p| p.name()).collect();
                format!("unknown crash point '{s}' (known: {})", known.join(", "))
            })
    }

    pub fn side(self) -> Side {
        match self {
            CrashPoint::MidCut | CrashPoint::MidTransfer | CrashPoint::AfterAck => Side::Supervisor,
            CrashPoint::AfterCommit
            | CrashPoint::MidApply
            | CrashPoint::AckBeforeCommit
            | CrashPoint::MidPreship => Side::Receiver,
        }
    }
}

/// `held <point> epoch <E> parent <P>`: the point is held in the cut of
/// epoch E, whose parent (the generation the standby held before it) is P.
pub fn held_line(p: CrashPoint, epoch: u64, parent: u64) -> String {
    format!("held {} epoch {epoch} parent {parent}", p.name())
}

/// A [`held_line`], possibly followed by more fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub point: CrashPoint,
    pub epoch: u64,
    pub parent: u64,
}

pub fn parse_held(line: &str) -> Result<Held> {
    let bad = || format!("not a held line: '{line}'");
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["held", p, "epoch", e, "parent", par, ..] => Ok(Held {
            point: CrashPoint::parse(p)?,
            epoch: e.parse().map_err(|_| bad())?,
            parent: par.parse().map_err(|_| bad())?,
        }),
        _ => Err(bad()),
    }
}

/// Park the calling process for good: the rig kills it while held.
pub fn park() -> ! {
    loop {
        std::thread::park();
    }
}

/// The generation the standby must activate after a kill at the point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generation {
    /// The held cut's parent: nothing of epoch E is committed.
    Old,
    /// Epoch E itself.
    New,
    /// The point is not expected to be reached.
    None,
}

impl Generation {
    /// The epoch this generation names for a point held in `h`.
    pub fn epoch(self, h: &Held) -> Option<u64> {
        match self {
            Generation::Old => Some(h.parent),
            Generation::New => Some(h.epoch),
            Generation::None => None,
        }
    }
}

/// One line of `acceptance/crashpoint.expected`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub point: CrashPoint,
    pub generation: Generation,
    /// `whole`, `torn` or `not-reached`.
    pub outcome: String,
}

pub const OUTCOMES: [&str; 4] = ["whole", "torn", "not-reached", "wrong-generation"];

/// The case of `scenario` in the text of `acceptance/crashpoint.expected`.
pub fn case(text: &str, scenario: &str) -> Result<Case> {
    let mut found = Vec::new();
    for l in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let bad = |why: &str| format!("acceptance/crashpoint.expected: {why}: '{l}'");
        let [s, p, g, o] = l.split(' ').collect::<Vec<_>>()[..] else {
            return Err(bad("want <scenario> <point> <generation> <outcome>"));
        };
        let generation = match g {
            "old" => Generation::Old,
            "new" => Generation::New,
            "none" => Generation::None,
            _ => return Err(bad("generation is old, new or none")),
        };
        if !OUTCOMES.contains(&o) {
            return Err(bad(
                "outcome is whole, torn, not-reached or wrong-generation",
            ));
        }
        if (generation == Generation::None) != (o == "not-reached") {
            return Err(bad(
                "generation none goes with not-reached, and only with it",
            ));
        }
        let c = Case {
            point: CrashPoint::parse(p).map_err(|e| bad(&e))?,
            generation,
            outcome: o.to_string(),
        };
        if s == scenario {
            found.push(c);
        }
    }
    match &found[..] {
        [c] => Ok(c.clone()),
        [] => Err(format!(
            "acceptance/crashpoint.expected has no line for '{scenario}'"
        )),
        _ => Err(format!(
            "acceptance/crashpoint.expected lists '{scenario}' twice"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED: &str = include_str!("../../../acceptance/crashpoint.expected");

    #[test]
    fn names_round_trip_and_held_lines_parse() {
        for p in CrashPoint::ALL {
            assert_eq!(CrashPoint::parse(p.name()).unwrap(), p);
            let h = parse_held(&format!("{} pages 3 of 7", held_line(p, 9, 8))).unwrap();
            assert_eq!(
                h,
                Held {
                    point: p,
                    epoch: 9,
                    parent: 8
                }
            );
        }
        assert!(
            CrashPoint::parse("mid")
                .unwrap_err()
                .contains("known: mid-cut")
        );
        assert!(parse_held("held mid-cut epoch x parent 1").is_err());
        assert!(parse_held("armed 5").is_err());
    }

    #[test]
    fn generations_name_the_parent_or_the_held_epoch() {
        let h = Held {
            point: CrashPoint::MidCut,
            epoch: 7,
            parent: 6,
        };
        assert_eq!(Generation::Old.epoch(&h), Some(6));
        assert_eq!(Generation::New.epoch(&h), Some(7));
        assert_eq!(Generation::None.epoch(&h), None);
    }

    /// Every point that exists without a plant has a clean case; the
    /// acceptance file parses.
    #[test]
    fn the_acceptance_file_covers_every_point() {
        for p in CrashPoint::ALL.into_iter().filter(|p| !p.planted()) {
            let c = case(EXPECTED, &format!("crash-{}", p.name())).unwrap();
            assert_eq!((c.point, c.outcome.as_str()), (p, "whole"));
        }
        let plant = case(EXPECTED, "crash-mid-apply-no-redo").unwrap();
        assert_eq!(
            (plant.point, plant.generation, plant.outcome.as_str()),
            (CrashPoint::MidApply, Generation::New, "torn")
        );
        let early = case(EXPECTED, "crash-ack-before-commit").unwrap();
        assert_eq!(
            (early.point, early.generation, early.outcome.as_str()),
            (
                CrashPoint::AckBeforeCommit,
                Generation::New,
                "wrong-generation"
            )
        );
        assert_eq!(
            case(EXPECTED, "crash-unreached").unwrap().outcome,
            "not-reached"
        );
        assert!(case(EXPECTED, "poc").unwrap_err().contains("no line"));
        assert!(
            case("a mid-cut new whole\na mid-cut new whole\n", "a")
                .unwrap_err()
                .contains("twice")
        );
        assert!(case("a mid-cut none whole\n", "a").is_err());
    }
}
