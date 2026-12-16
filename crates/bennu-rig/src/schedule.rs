//! Seed -> schedule (PRD "Fault injection"): one seed fixes the workload,
//! the kill point and the link faults of a run. Pure, so the same seed
//! always gives the same schedule and a run can be replayed from its seed.
//!
//! Every fault is event-triggered: it fires on the client's n-th
//! acknowledgement, never at a wall-clock time. A witness flap also heals
//! after [`FLAP_MAX`] cut, so its end never waits for a held reply.

use std::fmt::Write as _;

/// Bounds of the drawn values. Small, so a journey run stays well inside the
/// e2e time budget.
pub const KILL_AFTER_ACK: (u64, u64) = (3, 30);
/// Transactions after the kill ack. The kill must land while the client
/// still sends, or the run is INVALID (client-idle-after-kill); at the
/// journey's 10 ms interval the minimum leaves about a second for the
/// trigger and the cuts, which under host load were seen to take over half
/// a second. An unprotected run never sends them: it stalls at the kill.
pub const EXTRA_TRANSACTIONS: (u64, u64) = (100, 130);
pub const PAYLOAD_BYTES: (u64, u64) = (16, 512);
/// One-way netem delay on the replication link, microseconds.
pub const REPL_DELAY_US: (u64, u64) = (0, 2_000);
/// Witness link flaps per run.
pub const WITNESS_FLAPS: (u64, u64) = (0, 2);
/// The longest a witness flap stays cut: it heals on its restore ack or
/// after this, whichever comes first (TASK-0175). A restore that waited
/// for its ack alone could deadlock the run: a primary whose acks take
/// over the holder timeout reads the lease before each release, so with
/// its witness link cut no reply is released and no further ack comes
/// (PRD decision 15 holds output by design). Longer than the witness's
/// holder timeout (50 ms), so the witness does lose the node.
pub const FLAP_MAX: std::time::Duration = std::time::Duration::from_millis(200);

/// Netem shaping for one link, applied on both veth ends (netem shapes
/// egress only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Netem {
    /// One way, so the round trip adds twice this.
    pub delay_us: u64,
    /// Rate cap each way (netem `rate`), Mbit/s; `None`: the veth's own.
    /// Eval runs set it (a shaped link); the seed never draws it.
    pub rate_mbit: Option<u32>,
}

impl Netem {
    pub fn is_set(self) -> bool {
        self.delay_us > 0 || self.rate_mbit.is_some()
    }

    /// The link as the eval table names it: `clear` (no delay), `veth`
    /// (unshaped, whatever delay the seed drew), else rate and round trip,
    /// e.g. `1000mbit rtt 5ms`. Pure.
    pub fn label(self) -> String {
        match self.rate_mbit {
            None if self.delay_us == 0 => "clear".into(),
            None => "veth".into(),
            Some(r) => format!("{r}mbit rtt {}ms", 2.0 * self.delay_us as f64 / 1000.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Cut(String),
    Restore(String),
}

/// A link fault fired when the client log shows its `after_ack`-th ack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub after_ack: u64,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub seed: u64,
    /// Transactions the client sends in total.
    pub transactions: u64,
    pub payload_bytes: u64,
    /// The primary is killed on this ack (K in the manifest).
    pub kill_after_ack: u64,
    pub repl_netem: Netem,
    /// Link faults before the kill, ordered by `after_ack`. Only links whose
    /// loss the scenario tolerates (the witness links) are faulted.
    pub faults: Vec<Fault>,
}

/// splitmix64: tiny, well-mixed, and stable across platforms and Rust
/// versions (std's hashers are not guaranteed to be).
pub(crate) struct SplitMix64(pub(crate) u64);

impl SplitMix64 {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform enough in `lo..=hi`; the modulo bias is irrelevant here.
    pub(crate) fn range(&mut self, (lo, hi): (u64, u64)) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }

    /// Uniform in [0, 1): the top 53 bits.
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The schedule of a run. `witness_links` are the links that may flap.
pub fn schedule(seed: u64, witness_links: &[String]) -> Schedule {
    let mut r = SplitMix64(seed);
    let kill_after_ack = r.range(KILL_AFTER_ACK);
    let transactions = kill_after_ack + r.range(EXTRA_TRANSACTIONS);
    let payload_bytes = r.range(PAYLOAD_BYTES);
    let repl_netem = Netem {
        delay_us: r.range(REPL_DELAY_US),
        rate_mbit: None,
    };
    let mut faults = Vec::new();
    if !witness_links.is_empty() {
        let n = witness_links.len() as u64;
        let first = r.range((0, n - 1));
        // Each flap on a different link, so a cut never meets a cut link.
        for i in 0..r.range(WITNESS_FLAPS).min(n) {
            let link = &witness_links[((first + i) % n) as usize];
            // Cut and restore strictly before the kill ack.
            let cut = r.range((1, kill_after_ack - 1));
            let restore = r.range((cut, kill_after_ack - 1));
            faults.push(Fault {
                after_ack: cut,
                action: Action::Cut(link.clone()),
            });
            faults.push(Fault {
                after_ack: restore,
                action: Action::Restore(link.clone()),
            });
        }
    }
    // Stable sort: a cut stays before its restore on the same ack.
    faults.sort_by_key(|f| f.after_ack);
    Schedule {
        seed,
        transactions,
        payload_bytes,
        kill_after_ack,
        repl_netem,
        faults,
    }
}

impl Schedule {
    /// Text form for the run's artifact directory.
    pub fn render(&self) -> String {
        let mut s = format!(
            "bennu-schedule 1\nseed {}\ntransactions {}\npayload-bytes {}\nkill-after-ack {}\nrepl-delay-us {}\n",
            self.seed,
            self.transactions,
            self.payload_bytes,
            self.kill_after_ack,
            self.repl_netem.delay_us
        );
        if let Some(r) = self.repl_netem.rate_mbit {
            let _ = writeln!(s, "repl-rate-mbit {r}");
        }
        for f in &self.faults {
            let (verb, link) = match &f.action {
                Action::Cut(l) => ("cut", l),
                Action::Restore(l) => ("restore", l),
            };
            let _ = writeln!(s, "fault after-ack {} {verb} {link}", f.after_ack);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wit() -> Vec<String> {
        vec!["primary-wit".into(), "standby-wit".into()]
    }

    #[test]
    fn same_seed_same_schedule() {
        for seed in [0, 1, 42, u64::MAX] {
            assert_eq!(schedule(seed, &wit()), schedule(seed, &wit()));
            assert_eq!(
                schedule(seed, &wit()).render(),
                schedule(seed, &wit()).render()
            );
        }
    }

    #[test]
    fn different_seeds_differ() {
        // Pairwise over a fixed sample, compared without the seed field, so
        // a schedule cannot differ only because it records its seed.
        let strip = |s: Schedule| Schedule { seed: 0, ..s };
        let all: Vec<Schedule> = (0..64).map(|s| strip(schedule(s, &wit()))).collect();
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate().skip(i + 1) {
                assert_ne!(a, b, "seeds {i} and {j} give the same schedule");
            }
        }
    }

    #[test]
    fn schedules_stay_in_bounds_and_faults_precede_the_kill() {
        for seed in 0..2000 {
            let s = schedule(seed, &wit());
            assert!((KILL_AFTER_ACK.0..=KILL_AFTER_ACK.1).contains(&s.kill_after_ack));
            assert!(s.transactions > s.kill_after_ack);
            assert!(
                s.faults
                    .windows(2)
                    .all(|w| w[0].after_ack <= w[1].after_ack)
            );
            assert!(s.faults.iter().all(|f| f.after_ack < s.kill_after_ack));
            // Applying the faults in order never cuts a cut link or restores
            // an intact one (tc would refuse), and ends with all restored.
            let mut cut = std::collections::BTreeSet::new();
            for f in &s.faults {
                match &f.action {
                    Action::Cut(l) => assert!(cut.insert(l), "seed {seed}: {l} cut twice"),
                    Action::Restore(l) => assert!(cut.remove(l), "seed {seed}: {l} not cut"),
                }
            }
            assert!(cut.is_empty(), "seed {seed}: left cut: {cut:?}");
            for (i, f) in s.faults.iter().enumerate() {
                if let Action::Cut(l) = &f.action {
                    assert!(
                        s.faults[i + 1..]
                            .iter()
                            .any(|g| g.action == Action::Restore(l.clone())),
                        "seed {seed}: cut of {l} never restored"
                    );
                }
            }
        }
    }

    #[test]
    fn no_witness_links_means_no_faults() {
        assert!((0..100).all(|s| schedule(s, &[]).faults.is_empty()));
    }

    #[test]
    fn known_seed_is_pinned() {
        // A change to the generator changes every replay; this makes it a
        // deliberate, visible change.
        let s = schedule(1, &wit());
        assert_eq!(s.render(), schedule(1, &wit()).render());
        assert_eq!(
            (s.kill_after_ack, s.transactions, s.payload_bytes),
            PINNED_SEED_1
        );
    }

    const PINNED_SEED_1: (u64, u64, u64) = (12, 135, 255);
}
