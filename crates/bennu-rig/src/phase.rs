//! The primary's protection phase (TASK-0169), owned by the supervisor:
//! it sets it where the phase changes, and every consumer reads it, from
//! the heartbeat or the status file, instead of inferring it from a
//! parent epoch of 0, nothing held, or a first batch.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::rig::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// A standby is being seeded: the seed is not acknowledged yet, the
    /// gate holds everything.
    Seeding,
    /// Every release waits for the standby's ack of its epoch.
    Protected,
    /// No standby: the gate is open under the witness's sole grant
    /// (PRD decision 15).
    Unprotected,
}

impl Phase {
    pub fn word(self) -> &'static str {
        match self {
            Phase::Seeding => "seeding",
            Phase::Protected => "protected",
            Phase::Unprotected => "unprotected",
        }
    }

    /// Pure.
    pub fn parse(w: &str) -> Result<Phase> {
        [Phase::Seeding, Phase::Protected, Phase::Unprotected]
            .into_iter()
            .find(|p| p.word() == w)
            .ok_or_else(|| format!("unknown phase '{w}'"))
    }
}

/// The phase, shared by the supervisor (the one writer) with its
/// heartbeat threads.
#[derive(Debug)]
pub struct Shared(AtomicU8);

impl Shared {
    pub const fn new(p: Phase) -> Shared {
        Shared(AtomicU8::new(p as u8))
    }

    pub fn get(&self) -> Phase {
        match self.0.load(Ordering::SeqCst) {
            0 => Phase::Seeding,
            1 => Phase::Protected,
            _ => Phase::Unprotected,
        }
    }

    pub fn set(&self, p: Phase) {
        self.0.store(p as u8, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip() {
        for p in [Phase::Seeding, Phase::Protected, Phase::Unprotected] {
            assert_eq!(Phase::parse(p.word()).unwrap(), p);
            let s = Shared::new(Phase::Seeding);
            s.set(p);
            assert_eq!(s.get(), p);
        }
        assert!(Phase::parse("sole").is_err());
    }
}
