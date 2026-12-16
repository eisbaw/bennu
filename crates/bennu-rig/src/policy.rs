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
//! - output-bg: output, plus a background cut once `background` has
//!   passed since the last cut with nothing held. It ships the dirty set
//!   while the guest is silent, so the first output after a long silence
//!   pays for at most `background` of dirtying instead of all of it. Its
//!   release lets nothing out unless a frame was held between the
//!   decision and the stop; the gate needs every closed epoch released
//!   before the next, so the release is not skipped.

use std::time::Duration;

/// `--policy` when none is given (PRD decision 8): cut on output, plus
/// background cuts while the guest is silent.
/// A run that needs cuts while the guest is silent at a fixed pace (a
/// fixed epoch count, a fault on the batch after a held client) pins
/// `periodic`; one that needs none while it is silent pins `output`.
pub const DEFAULT: &str = "output-bg";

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
        /// output-bg: cut this long after the last cut with nothing held.
        background: Option<Duration>,
    },
}

/// Defaults per policy; `--period-ms` and `--min-gap-ms` override them.
/// Periodic and idle: the Xen paper used 25 ms; 50 ms is PoC-A..C's period, so
/// the earlier measurements compare.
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
/// output-bg: the background interval when `--background-ms` is not given.
pub const BACKGROUND: Duration = Duration::from_secs(1);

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
    /// output-bg: nothing held, `background` passed since the last cut.
    Background,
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
            Trigger::Background => "background",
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
        Policy::Output {
            min_gap,
            background,
        } => {
            if o.held > 0 {
                (o.since_release >= min_gap).then_some(Trigger::Output)
            } else {
                background
                    .is_some_and(|b| o.since_cut >= b)
                    .then_some(Trigger::Background)
            }
        }
    }
}

/// output-bg: how long from now until the background cut is due (`None`:
/// no background). Pure; lets an event wait wake in time.
pub fn background_due(p: &Policy, since_cut: Duration) -> Option<Duration> {
    match *p {
        Policy::Output {
            background: Some(b),
            ..
        } => Some(b.saturating_sub(since_cut)),
        _ => None,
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

/// The second field of `/proc/<tid>/schedstat`: time runnable but waiting
/// for a CPU, ns.
pub fn parse_schedstat_wait(text: &str) -> Option<u64> {
    text.split_whitespace().nth(1)?.parse().ok()
}

/// The first two fields of `/proc/<tid>/schedstat` summed: time on a CPU
/// plus time runnable but waiting for one, ns.
pub fn parse_schedstat_busy(text: &str) -> Option<u64> {
    let mut w = text.split_whitespace();
    let on_cpu: u64 = w.next()?.parse().ok()?;
    let waiting: u64 = w.next()?.parse().ok()?;
    Some(on_cpu + waiting)
}

/// The thread group (process id) of `/proc/<tid>/status`.
pub fn parse_status_tgid(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix("Tgid:"))?
        .trim()
        .parse()
        .ok()
}

/// Major page faults (field 12) of `/proc/<tid>/stat`; the command name in
/// parentheses may hold spaces, so fields count from its closing one.
pub fn parse_stat_majflt(text: &str) -> Option<u64> {
    text.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(9)?
        .parse()
        .ok()
}

/// Parse `--policy`.
pub fn parse(
    name: &str,
    period: Option<Duration>,
    min_gap: Option<Duration>,
    background: Option<Duration>,
) -> Result<Policy, String> {
    let period = period.unwrap_or(PERIOD);
    if background.is_some() && name != "output-bg" {
        return Err(format!(
            "--background-ms needs --policy output-bg, not {name}"
        ));
    }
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
            background: None,
        }),
        "output-bg" => Ok(Policy::Output {
            min_gap: min_gap.unwrap_or(Duration::ZERO),
            background: Some(background.unwrap_or(BACKGROUND)),
        }),
        p => Err(format!(
            "--policy {p}: known: periodic, sense, idle, output, output-bg"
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
        let p = Policy::Output {
            min_gap: ms(5),
            background: None,
        };
        let o = |held, since_release| Obs {
            held,
            since_release: ms(since_release),
            since_cut: ms(1000),
            busy_pct: 0,
        };
        assert_eq!(decide(&p, &o(0, 1000)), None);
        assert_eq!(decide(&p, &o(1, 4)), None);
        assert_eq!(decide(&p, &o(1, 5)), Some(Trigger::Output));
        let no_gap = Policy::Output {
            min_gap: ms(0),
            background: None,
        };
        assert_eq!(decide(&no_gap, &o(1, 0)), Some(Trigger::Output));
        assert_eq!(background_due(&p, ms(3)), None);
    }

    /// Held output always wins (and waits for min_gap, never turning into a
    /// background cut); with nothing held the background cut comes once
    /// `background` has passed since the last cut, not the last release.
    #[test]
    fn output_bg_cuts_in_the_background_only_when_nothing_is_held() {
        let p = Policy::Output {
            min_gap: ms(5),
            background: Some(ms(1000)),
        };
        let o = |held, since_cut, since_release| Obs {
            held,
            since_cut: ms(since_cut),
            since_release: ms(since_release),
            busy_pct: 0,
        };
        assert_eq!(decide(&p, &o(0, 999, 5000)), None);
        assert_eq!(decide(&p, &o(0, 1000, 0)), Some(Trigger::Background));
        assert_eq!(decide(&p, &o(1, 5000, 4)), None);
        assert_eq!(decide(&p, &o(1, 5000, 5)), Some(Trigger::Output));
        assert_eq!(background_due(&p, ms(300)), Some(ms(700)));
        assert_eq!(background_due(&p, ms(3000)), Some(ms(0)));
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
        assert_eq!(parse_schedstat_busy("123456 789 10\n"), Some(124_245));
        assert_eq!(parse_schedstat_busy("123456\n"), None);
        let status = "Name:\tqemu\nUmask:\t0022\nState:\tS\nTgid:\t4242\nNgid:\t0\nPid:\t4250\n";
        assert_eq!(parse_status_tgid(status), Some(4242));
        assert_eq!(parse_status_tgid("Name:\tx\n"), None);
    }

    #[test]
    fn parses_names() {
        let output = Policy::Output {
            min_gap: ms(0),
            background: None,
        };
        assert_eq!(parse("output", None, None, None), Ok(output));
        assert_eq!(
            parse("periodic", Some(ms(25)), None, None),
            Ok(Policy::Periodic { period: ms(25) })
        );
        assert!(parse("sometimes", None, None, None).is_err());
        assert_eq!(
            parse("output-bg", None, None, None),
            Ok(Policy::Output {
                min_gap: ms(0),
                background: Some(BACKGROUND)
            })
        );
        assert_eq!(
            parse("output-bg", None, None, Some(ms(250))),
            Ok(Policy::Output {
                min_gap: ms(0),
                background: Some(ms(250))
            })
        );
        assert!(parse("output", None, None, Some(ms(250))).is_err());
        // PRD decision 8: output-bg unless a run pins another policy.
        assert_eq!(
            parse(DEFAULT, None, None, None),
            Ok(Policy::Output {
                min_gap: ms(0),
                background: Some(BACKGROUND)
            })
        );
    }
}
