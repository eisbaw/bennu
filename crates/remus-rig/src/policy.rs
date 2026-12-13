//! Cut policies (PRD decision 8), pure: given what the supervisor observed
//! since the last epoch, cut now or keep waiting. The observations (the
//! clock, the gate's backlog, the vCPU's CPU time) are read by
//! `supervisor.rs`; nothing here does IO.
//!
//! - periodic: a fixed tick from the start; ticks that pass while an
//!   epoch is in flight are skipped ([`crate::checkpoint::next_tick`]).
//! - sense ("when it makes sense"): as soon as the previous batch is
//!   acknowledged, but not before `min_gap` after its release. With one
//!   batch in flight (no pipelining, PRD non-goal) the supervisor only
//!   decides once the previous batch is acknowledged, so the dirty-volume
//!   arm of decision 8 can never be the deciding one: it is not built.
//! - idle: once `period` has passed since the last cut, at the first
//!   observation window in which the vCPU thread ran at most `busy_max`
//!   percent of the time (host-side, no guest agent); forced at
//!   `period + max_defer`, so a guest that never idles still commits.
//! - output ("on external observation"): only when the gate holds output
//!   of the filling epoch, not before `min_gap` after the last release.
//!   The trigger reads the plug's own backlog, the queue every guest frame
//!   of every protocol passes (ARP and bare ACKs included), so it sees
//!   what the gate holds. Frames released but not yet sent also count:
//!   that can only cause an extra cut, never a missed one.

use std::time::Duration;

/// `--policy` when none is given (PRD decision 8): cut on output. A run
/// that needs cuts while the guest is silent (a fixed epoch count, a
/// fault on the batch after a held client) pins `periodic`.
pub const DEFAULT: &str = "output";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    Periodic {
        period: Duration,
    },
    Sense {
        min_gap: Duration,
    },
    Idle {
        period: Duration,
        busy_max_pct: u64,
        max_defer: Duration,
    },
    Output {
        min_gap: Duration,
    },
}

/// Defaults per policy; `--period-ms` and `--min-gap-ms` override them.
/// Periodic and idle: Remus used 25 ms; 50 ms is PoC-A..C's period, so the
/// earlier measurements compare.
pub const PERIOD: Duration = Duration::from_millis(50);
/// sense: gap after a release, so the guest runs between back-to-back cuts.
pub const SENSE_MIN_GAP: Duration = Duration::from_millis(10);
/// idle: a vCPU thread on the CPU at most this share of a window is idle
/// (KVM halt polling burns some CPU in an idle guest).
pub const IDLE_BUSY_MAX_PCT: u64 = 20;
pub const IDLE_MAX_DEFER: Duration = Duration::from_millis(50);
/// How often the supervisor observes while it waits (idle: the busy
/// window). Adds up to this much to the packet hold under `output`.
pub const POLL: Duration = Duration::from_micros(500);
pub const IDLE_WINDOW: Duration = Duration::from_millis(2);
/// output: frames held this long in the filling epoch without a cut is a
/// stalled epoch, and the supervisor stops with an error. Far above any
/// cut cycle, far below the client's reply timeout.
pub const STALL: Duration = Duration::from_secs(1);

/// What triggered a cut (`trigger` in `supervisor.log`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// The first cut (the seed), whatever the policy.
    Seed,
    Tick,
    Acked,
    Idle,
    Forced,
    Output,
}

impl Trigger {
    pub fn word(self) -> &'static str {
        match self {
            Trigger::Seed => "seed",
            Trigger::Tick => "tick",
            Trigger::Acked => "acked",
            Trigger::Idle => "idle",
            Trigger::Forced => "forced",
            Trigger::Output => "output",
        }
    }
}

/// One observation while waiting for the next cut.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Obs {
    /// Since the previous cut's `stop`.
    pub since_cut: Duration,
    /// Since the previous epoch's release.
    pub since_release: Duration,
    /// Frames the gate holds in the filling epoch, as the trigger sees it
    /// (`output` only).
    pub held: u64,
    /// The vCPU thread's share of the last window on the CPU, percent
    /// (`idle` only).
    pub busy_pct: u64,
}

/// Cut now (and why) or keep waiting. Not for `Periodic`, which follows
/// its tick schedule instead.
pub fn decide(p: &Policy, o: &Obs) -> Option<Trigger> {
    match *p {
        Policy::Periodic { .. } => None,
        Policy::Sense { min_gap } => (o.since_release >= min_gap).then_some(Trigger::Acked),
        Policy::Idle {
            period,
            busy_max_pct,
            max_defer,
        } => {
            if o.since_cut >= period + max_defer {
                Some(Trigger::Forced)
            } else if o.since_cut >= period && o.busy_pct <= busy_max_pct {
                Some(Trigger::Idle)
            } else {
                None
            }
        }
        Policy::Output { min_gap } => {
            (o.held > 0 && o.since_release >= min_gap).then_some(Trigger::Output)
        }
    }
}

/// Busy share in percent of a window from CPU-time and wall-clock deltas.
pub fn busy_pct(cpu: Duration, wall: Duration) -> u64 {
    if wall.is_zero() {
        return 100;
    }
    (cpu.as_nanos() * 100 / wall.as_nanos()) as u64
}

/// The first field of `/proc/<tid>/schedstat`: time on the CPU, ns.
pub fn parse_schedstat(text: &str) -> Result<u64, String> {
    text.split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("schedstat: no CPU time in '{}'", text.trim()))
}

/// Parse `--policy`.
pub fn parse(
    name: &str,
    period: Option<Duration>,
    min_gap: Option<Duration>,
) -> Result<Policy, String> {
    let period = period.unwrap_or(PERIOD);
    match name {
        "periodic" => Ok(Policy::Periodic { period }),
        "sense" => Ok(Policy::Sense {
            min_gap: min_gap.unwrap_or(SENSE_MIN_GAP),
        }),
        "idle" => Ok(Policy::Idle {
            period,
            busy_max_pct: IDLE_BUSY_MAX_PCT,
            max_defer: IDLE_MAX_DEFER,
        }),
        "output" => Ok(Policy::Output {
            min_gap: min_gap.unwrap_or(Duration::ZERO),
        }),
        p => Err(format!(
            "--policy {p}: known: periodic, sense, idle, output"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn output_cuts_only_on_held_frames_after_the_gap() {
        let p = Policy::Output { min_gap: ms(5) };
        let o = |held, since_release| Obs {
            held,
            since_release: ms(since_release),
            since_cut: ms(1000),
            busy_pct: 0,
        };
        assert_eq!(decide(&p, &o(0, 1000)), None);
        assert_eq!(decide(&p, &o(1, 4)), None);
        assert_eq!(decide(&p, &o(1, 5)), Some(Trigger::Output));
        let no_gap = Policy::Output { min_gap: ms(0) };
        assert_eq!(decide(&no_gap, &o(1, 0)), Some(Trigger::Output));
    }

    #[test]
    fn idle_waits_for_period_then_idle_or_forces() {
        let p = Policy::Idle {
            period: ms(50),
            busy_max_pct: 20,
            max_defer: ms(50),
        };
        let o = |since_cut, busy_pct| Obs {
            since_cut: ms(since_cut),
            busy_pct,
            ..Obs::default()
        };
        assert_eq!(decide(&p, &o(49, 0)), None);
        assert_eq!(decide(&p, &o(50, 0)), Some(Trigger::Idle));
        assert_eq!(decide(&p, &o(60, 20)), Some(Trigger::Idle));
        assert_eq!(decide(&p, &o(60, 21)), None);
        assert_eq!(decide(&p, &o(99, 100)), None);
        assert_eq!(decide(&p, &o(100, 100)), Some(Trigger::Forced));
    }

    #[test]
    fn sense_cuts_after_the_gap_whatever_else() {
        let p = Policy::Sense { min_gap: ms(10) };
        let o = |r| Obs {
            since_release: ms(r),
            ..Obs::default()
        };
        assert_eq!(decide(&p, &o(9)), None);
        assert_eq!(decide(&p, &o(10)), Some(Trigger::Acked));
        assert_eq!(decide(&Policy::Periodic { period: ms(1) }, &o(99)), None);
    }

    #[test]
    fn busy_share_and_schedstat() {
        assert_eq!(busy_pct(ms(1), ms(2)), 50);
        assert_eq!(busy_pct(ms(0), ms(2)), 0);
        assert_eq!(busy_pct(ms(1), Duration::ZERO), 100);
        assert_eq!(parse_schedstat("123456 789 10\n"), Ok(123_456));
        assert!(parse_schedstat("").is_err());
    }

    #[test]
    fn parses_names() {
        assert_eq!(
            parse("output", None, None),
            Ok(Policy::Output { min_gap: ms(0) })
        );
        assert_eq!(
            parse("periodic", Some(ms(25)), None),
            Ok(Policy::Periodic { period: ms(25) })
        );
        assert!(parse("sometimes", None, None).is_err());
        // PRD decision 8: output unless a run pins another policy.
        assert_eq!(
            parse(DEFAULT, None, None),
            Ok(Policy::Output { min_gap: ms(0) })
        );
    }
}
