//! Network weather on the replication link (TASK-0128): a schedule of
//! netem conditions the rig applies mid-run, and the named cases of the
//! `weather-*` scenarios. Pure; the rig applies a step
//! ([`crate::rig::Rig::weather`]) and the fence journey times the steps.
//!
//! Every step is a netem change, outages included (`down` is 100 % loss,
//! `up` clears it): the fence's switch-port cut stays a separate filter,
//! so weather that clears can never lift a fence.
//!
//! Limit: one kernel and one host CPU pool. This exercises the protocol's
//! timing and recovery under loss, delay and outages, not a NIC, a real
//! switch or two kernels.

use crate::rig::Result;

/// The link every case shapes.
pub const LINK: &str = "primary-repl";

/// Which ends of the link a step changes (netem shapes egress only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    /// Both: the condition holds each way.
    Both,
    /// The node-side end only: what the primary sends toward the standby.
    FromNode,
}

/// One change of the link's netem, `at_ms` after the schedule starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub at_ms: u64,
    /// A name for the rig log (`weather <link> <label>`).
    pub label: String,
    /// netem arguments, e.g. `loss 1%`; empty clears the condition.
    pub netem: String,
    pub ends: Ends,
    /// The data band only: heartbeats keep a clear band, so
    /// the case shows the replication stream alone (TASK-0148).
    pub data_only: bool,
}

/// What a case's manifest declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// The primary rides it out and keeps serving.
    RideOut,
    /// The standby detects, claims, the witness fences, the standby
    /// serves (a spurious but safe failover).
    Failover,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub steps: Vec<Step>,
    pub expect: Expect,
    /// Whether the primary is still protected at the end (TASK-0154): a
    /// ride-out longer than `--unprotected-after` ends sole, unprotected.
    pub protected: bool,
    /// Client transactions after the fault in a ride-out run (`None`: the
    /// journey's default), so the client outlasts a long schedule.
    pub transactions: Option<u64>,
}

/// netem's own arguments for an outage step.
const DOWN: &str = "loss 100%";

fn step(at_ms: u64, label: &str, netem: &str, ends: Ends) -> Step {
    Step {
        at_ms,
        label: label.into(),
        netem: netem.into(),
        ends,
        data_only: false,
    }
}

fn steady(label: &str, netem: &str, ends: Ends) -> Case {
    Case {
        steps: vec![step(0, label, netem, ends)],
        expect: Expect::RideOut,
        protected: true,
        transactions: None,
    }
}

/// Down at 0, up after `ms`.
fn outage(ms: u64, expect: Expect) -> Case {
    Case {
        steps: vec![
            step(0, "down", DOWN, Ends::Both),
            step(ms, "up", "", Ends::Both),
        ],
        expect,
        protected: u128::from(ms) < crate::supervisor::UNPROTECTED_AFTER.as_millis(),
        transactions: None,
    }
}

/// The detection timeout is 50 ms from the last heartbeat (sent every
/// 10 ms): an outage of 50 ms or more makes the standby claim, and the
/// witness, which hears the primary on its own link, refuses; every
/// outage case is a ride-out. A flap of 30 ms stays under the timeout.
pub const FLAP_DOWN_MS: u64 = 30;
pub const FLAP_PERIOD_MS: u64 = 100;
pub const FLAPS: u64 = 10;

/// `burst-t` (TASK-0153): bursts bounded in time, as a real link has
/// them, instead of netem's per-packet Gilbert-Elliott chain (which on a
/// stalled stream advances only once per retransmission, so its "bursts"
/// stretch with the backoff). Each burst is a whole outage of the link,
/// both bands and both ends in one step, lasting a uniform
/// [`BURST_MS`]; the gap from one burst's end to the next one's start is
/// exponential with mean [`BURST_GAP_MEAN_MS`], so about one burst starts
/// every 200 ms. Gaps are at least [`BURST_GAP_MIN_MS`]. The schedule
/// covers [`BURST_SPAN_MS`].
pub const BURST_MS: (u64, u64) = (1, 40);
pub const BURST_GAP_MEAN_MS: f64 = 180.0;
pub const BURST_GAP_MIN_MS: u64 = 1;
pub const BURST_SPAN_MS: u64 = 6000;
/// Enough transactions for the client to outlast the schedule (about
/// 60 per second on a clear link, fewer under bursts).
const BURST_TRANSACTIONS: u64 = 400;

/// The `burst-t` schedule of `seed`. Pure.
pub fn time_bursts(seed: u64) -> Vec<Step> {
    let mut r = crate::schedule::SplitMix64(seed ^ 0x0062_7572_7374_2d74);
    let mut steps = Vec::new();
    let mut t = 0;
    while t < BURST_SPAN_MS {
        let len = r.range(BURST_MS);
        steps.push(step(t, "down", DOWN, Ends::Both));
        steps.push(step(t + len, "up", "", Ends::Both));
        let gap = -BURST_GAP_MEAN_MS * (1.0 - r.unit()).ln();
        t += len + (gap.round() as u64).max(BURST_GAP_MIN_MS);
    }
    steps
}

/// The case of a `weather-<name>` scenario; `seed` draws the `burst-t`
/// schedule. Pure.
pub fn case(name: &str, seed: u64) -> Result<Case> {
    let both = Ends::Both;
    Ok(match name {
        "clear" => steady("clear", "", both),
        "rate-10m" => steady("rate-10m", "rate 10mbit", both),
        "rate-100m" => steady("rate-100m", "rate 100mbit", both),
        "rate-1g" => steady("rate-1g", "rate 1000mbit", both),
        "rate-10g" => steady("rate-10g", "rate 10000mbit", both),
        "jitter" => steady("jitter", "delay 2ms 2ms", both),
        "loss-0.1" => steady("loss-0-1pct", "loss 0.1%", both),
        "loss-1" => steady("loss-1pct", "loss 1%", both),
        "loss-5" => steady("loss-5pct", "loss 5%", both),
        // Gilbert-Elliott: 1 % chance to enter the bad state, 30 % to
        // leave it (bursts of about 3 packets), everything lost in it.
        "burst" => steady("burst", "loss gemodel 1% 30% 100% 0%", both),
        // The same bursts on the data band only: the replication stream
        // stalls while heartbeats get through (TASK-0148).
        "burst-t" => Case {
            steps: time_bursts(seed),
            expect: Expect::RideOut,
            protected: true,
            transactions: Some(BURST_TRANSACTIONS),
        },
        "burst-data" => Case {
            steps: vec![Step {
                data_only: true,
                ..step(0, "burst-data", "loss gemodel 1% 30% 100% 0%", both)
            }],
            expect: Expect::RideOut,
            protected: true,
            transactions: None,
        },
        "reorder" => steady("reorder", "delay 1ms reorder 25% 50% duplicate 1%", both),
        "oneway-loss" => steady("oneway-loss-5pct", "loss 5%", Ends::FromNode),
        // A lossy WAN: 25 ms each way and 1 % loss.
        "wan-loss" => steady("wan-loss", "delay 25ms loss 1%", both),
        "outage-20" => outage(20, Expect::RideOut),
        "outage-50" => outage(50, Expect::RideOut),
        "outage-80" => outage(80, Expect::RideOut),
        "outage-200" => outage(200, Expect::RideOut),
        "outage-2000" => outage(2000, Expect::RideOut),
        // The data band down for good, heartbeats clear (TASK-0136): the
        // standby never times out while the primary goes sole.
        "data-down" => Case {
            steps: vec![Step {
                data_only: true,
                ..step(0, "data-down", DOWN, both)
            }],
            expect: Expect::RideOut,
            protected: false,
            transactions: None,
        },
        "flap" => Case {
            steps: (0..FLAPS)
                .flat_map(|i| {
                    let t = i * FLAP_PERIOD_MS;
                    [
                        step(t, "down", DOWN, both),
                        step(t + FLAP_DOWN_MS, "up", "", both),
                    ]
                })
                .collect(),
            expect: Expect::RideOut,
            protected: true,
            transactions: None,
        },
        _ => return Err(format!("unknown weather '{name}'")),
    })
}

/// A planted bug a weather scenario carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    /// The supervisor releases each epoch as its batch goes to the
    /// socket, not on the standby's ack (`-kill` only).
    ReleaseOnSend,
    /// The witness grants on the claim alone, without its own silence
    /// from the holder (ride-out cases only, TASK-0150).
    GrantOnClaim,
    /// Planted: the stale standby takes the lease's term on a stale-term
    /// refusal and claims on (`-kill` of `data-down` only, TASK-0136).
    AdoptTerm,
    /// Not a bug: the setting `--unprotected-after never`, the primary
    /// holds its output as long as the link is down (ride-outs only).
    Never,
}

/// `weather-<name>[-kill[-release-on-send]]` or
/// `weather-<name>-grant-on-claim`: the case name, whether the primary is
/// killed during the condition, and the plant. Pure.
pub fn parse_scenario(scenario: &str) -> Result<(&str, bool, Option<Plant>)> {
    let rest = scenario
        .strip_prefix("weather-")
        .ok_or_else(|| format!("{scenario}: not a weather scenario"))?;
    let (rest, plant) = if let Some(r) = rest.strip_suffix("-release-on-send") {
        (r, Some(Plant::ReleaseOnSend))
    } else if let Some(r) = rest.strip_suffix("-adopt-term") {
        (r, Some(Plant::AdoptTerm))
    } else if let Some(r) = rest.strip_suffix("-never") {
        (r, Some(Plant::Never))
    } else if let Some(r) = rest.strip_suffix("-grant-on-claim") {
        (r, Some(Plant::GrantOnClaim))
    } else {
        (rest, None)
    };
    let (name, kill) = match rest.strip_suffix("-kill") {
        Some(r) => (r, true),
        None => (rest, false),
    };
    match (plant, kill) {
        (Some(Plant::ReleaseOnSend), false) => {
            return Err(format!("{scenario}: the release-on-send plant needs -kill"));
        }
        (Some(Plant::AdoptTerm), _) if !kill || name != "data-down" => {
            return Err(format!(
                "{scenario}: the adopt-term plant is for data-down-kill"
            ));
        }
        (Some(Plant::GrantOnClaim | Plant::Never), true) => {
            return Err(format!(
                "{scenario}: the grant-on-claim plant is for ride-outs"
            ));
        }
        _ => {}
    }
    case(name, 0)?;
    Ok((name, kill, plant))
}

/// The netem arguments of the heartbeat band (heartbeats and ICMP):
/// the step's without a rate, so they never queue behind a batch, as on
/// the shaped links (TASK-0104). Loss, delay and outages hit them too.
/// Pure.
pub fn heartbeat_band(netem: &str) -> String {
    let mut out = Vec::new();
    let mut it = netem.split_whitespace();
    while let Some(w) = it.next() {
        if w == "rate" {
            it.next();
        } else {
            out.push(w);
        }
    }
    out.join(" ")
}

/// The `weather` artifact: the schedule as run. Pure.
pub fn render(name: &str, c: &Case, trigger_ack: u64, kill: bool) -> String {
    let mut s = format!(
        "bennu-weather 1\ncase {name}\nlink {LINK}\nstart-after-ack {trigger_ack}\nkill {kill}\n\
         expect {}\n",
        match c.expect {
            Expect::RideOut => "ride-out",
            Expect::Failover => "failover",
        }
    );
    for st in &c.steps {
        let ends = match st.ends {
            Ends::Both => "both",
            Ends::FromNode => "from-node",
        };
        let netem = if st.netem.is_empty() {
            "clear"
        } else {
            &st.netem
        };
        s.push_str(&format!(
            "step {} {} {ends} {netem}{}\n",
            st.at_ms,
            st.label,
            if st.data_only { " data-band-only" } else { "" }
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_case_parses_and_labels_are_names() {
        for n in [
            "clear",
            "rate-10m",
            "rate-100m",
            "rate-1g",
            "rate-10g",
            "jitter",
            "loss-0.1",
            "loss-1",
            "loss-5",
            "burst",
            "burst-data",
            "burst-t",
            "reorder",
            "oneway-loss",
            "wan-loss",
            "outage-20",
            "outage-50",
            "outage-80",
            "outage-200",
            "outage-2000",
            "data-down",
            "flap",
        ] {
            let c = case(n, 1).unwrap();
            assert!(!c.steps.is_empty(), "{n}");
            for s in &c.steps {
                bennu_harness::text::parse_name(&s.label).unwrap();
            }
            // Steps are in time order.
            assert!(c.steps.windows(2).all(|w| w[0].at_ms <= w[1].at_ms), "{n}");
        }
        assert!(case("hail", 1).is_err());
    }

    #[test]
    fn outages_end_up_and_flaps_stay_under_detection() {
        let c = case("outage-80", 1).unwrap();
        assert_eq!(c.steps.last().unwrap().netem, "");
        assert_eq!(c.steps.last().unwrap().at_ms, 80);
        let f = case("flap", 1).unwrap();
        assert_eq!(f.steps.len() as u64, 2 * FLAPS);
        const {
            assert!(
                FLAP_DOWN_MS + 10 < 50,
                "a flap plus one heartbeat period stays under 50 ms"
            )
        };
    }

    #[test]
    fn time_bursts_are_bounded_outages_about_one_per_200_ms() {
        for seed in 1..=8 {
            let s = time_bursts(seed);
            assert_eq!(s, time_bursts(seed), "the seed fixes the schedule");
            assert!(
                (20..=40).contains(&(s.len() / 2)),
                "{seed}: {} bursts",
                s.len() / 2
            );
            for p in s.chunks(2) {
                let (down, up) = (&p[0], &p[1]);
                assert_eq!((down.netem.as_str(), up.netem.as_str()), (DOWN, ""));
                assert!((down.ends, up.ends) == (Ends::Both, Ends::Both) && !down.data_only);
                let len = up.at_ms - down.at_ms;
                assert!((BURST_MS.0..=BURST_MS.1).contains(&len), "{seed}: {len} ms");
            }
            // The link is up again before the next burst.
            assert!(s.windows(2).all(|w| w[0].at_ms < w[1].at_ms), "{seed}");
            assert!(s[0].at_ms == 0 && s.last().unwrap().netem.is_empty());
        }
        assert_ne!(time_bursts(1), time_bursts(2));
    }

    #[test]
    fn scenario_names_split() {
        assert_eq!(
            parse_scenario("weather-loss-5").unwrap(),
            ("loss-5", false, None)
        );
        assert_eq!(
            parse_scenario("weather-loss-5-kill").unwrap(),
            ("loss-5", true, None)
        );
        assert_eq!(
            parse_scenario("weather-loss-5-kill-release-on-send").unwrap(),
            ("loss-5", true, Some(Plant::ReleaseOnSend))
        );
        assert!(parse_scenario("weather-loss-5-release-on-send").is_err());
        assert_eq!(
            parse_scenario("weather-outage-80-grant-on-claim").unwrap(),
            ("outage-80", false, Some(Plant::GrantOnClaim))
        );
        assert!(parse_scenario("weather-burst-kill-grant-on-claim").is_err());
        assert!(parse_scenario("weather-snow").is_err());
    }

    #[test]
    fn heartbeat_band_drops_only_the_rate() {
        assert_eq!(heartbeat_band("rate 10mbit"), "");
        assert_eq!(
            heartbeat_band("delay 2ms rate 1000mbit loss 1%"),
            "delay 2ms loss 1%"
        );
        assert_eq!(
            heartbeat_band("loss gemodel 1% 30% 100% 0%"),
            "loss gemodel 1% 30% 100% 0%"
        );
    }
}

/// A step's apply slower than this is flagged in the report: its outage
/// length is then known only to within the apply.
pub const SLOW_STEP_MS: f64 = 5.0;

/// The rig-log note of one applied step: stamped just before the first
/// netlink send and once the last one returned, so the step took effect
/// in between. Pure.
pub fn render_step_note(label: &str, before: u64, after: u64) -> String {
    format!("weather-step {label} before-t {before} after-t {after}")
}

/// One applied step, from its rig-log note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub label: String,
    pub before: u64,
    pub after: u64,
}

impl Applied {
    pub fn apply_ms(&self) -> f64 {
        self.after.saturating_sub(self.before) as f64 / 1e6
    }
}

/// Every applied step of a run, in order, from `rig.log`. Pure.
pub fn applied(rig_log: &str) -> Vec<Applied> {
    rig_log
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split(' ').collect();
            match w[..] {
                [
                    _,
                    "note",
                    "weather-step",
                    label,
                    "before-t",
                    b,
                    "after-t",
                    a,
                ] => Some(Applied {
                    label: label.to_string(),
                    before: b.parse().ok()?,
                    after: a.parse().ok()?,
                }),
                _ => None,
            }
        })
        .collect()
}

/// Each outage (a `down` step and the `up` after it), ms: at least
/// (`up` began - `down` took effect) and at most (`up` took effect -
/// `down` began). Pure.
pub fn outages(steps: &[Applied]) -> Vec<(f64, f64)> {
    let ms = |a: u64, b: u64| a.saturating_sub(b) as f64 / 1e6;
    steps
        .windows(2)
        .filter(|w| w[0].label == "down" && w[1].label == "up")
        .map(|w| (ms(w[1].before, w[0].after), ms(w[1].after, w[0].before)))
        .collect()
}

/// One `weather-*` run as the report reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub scenario: String,
    /// `PASS`, or the verdict and its reason codes.
    pub verdict: String,
    /// Ride-out runs: the condition's window (fault to the last ack).
    pub window: Option<crate::poc_report::PolicyRun>,
    /// From `fence-timing`, ms: the fault (the kill, or the first step of
    /// a failover case) to the standby's RARP and to the next reply.
    pub to_promoted_ms: Option<f64>,
    pub to_reply_ms: Option<f64>,
    /// The steps as applied (`rig.log`; empty for runs before TASK-0153).
    pub steps: Vec<Applied>,
}

/// The verdict line and reason codes of a `verdict` file. Pure.
pub fn verdict_codes(verdict: &str) -> String {
    let mut out: Vec<&str> = verdict
        .lines()
        .filter_map(|l| l.strip_prefix("verdict "))
        .collect();
    out.extend(
        verdict
            .lines()
            .filter_map(|l| l.strip_prefix("reason ").and_then(|r| r.split(' ').next())),
    );
    out.join(" ")
}

/// A `fence-timing` field, ms (`none` and absent are `None`). Pure.
pub fn timing_ms(fence_timing: &str, key: &str) -> Option<f64> {
    fence_timing
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(' '))
        .and_then(|v| v.parse().ok())
}

/// The impact table, one row per scenario, ranges over its runs. Pure.
pub fn table(runs: &[Run]) -> String {
    use crate::poc_report::range;
    let mut names: Vec<&str> = Vec::new();
    for r in runs {
        if !names.contains(&r.scenario.as_str()) {
            names.push(&r.scenario);
        }
    }
    let mut out = String::from(
        "| scenario | runs | verdicts | MB/s | KB/cut | cuts/s | hold p50 ms | hold p99 ms | pause p50 ms \
         | unreleased | fault -> promoted ms | fault -> next reply ms |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for n in names {
        let rs: Vec<&Run> = runs.iter().filter(|r| r.scenario == n).collect();
        let w: Vec<&crate::poc_report::PolicyRun> =
            rs.iter().filter_map(|r| r.window.as_ref()).collect();
        // Each distinct verdict with how many runs gave it.
        let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
        for r in &rs {
            *counts.entry(r.verdict.as_str()).or_default() += 1;
        }
        let verdicts: Vec<String> = counts.iter().map(|(v, k)| format!("{v} x{k}")).collect();
        out.push_str(&format!(
            "| {n} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            rs.len(),
            verdicts.join(" / "),
            range(w.iter().map(|p| p.bytes_per_s() / 1e6)),
            range(w.iter().filter_map(|p| p.bytes_per_ckpt()).map(|b| b / 1e3)),
            range(w.iter().map(|p| p.ckpts_per_s())),
            range(w.iter().filter_map(|p| p.hold_p50_ms)),
            range(w.iter().filter_map(|p| p.hold_p99_ms)),
            range(w.iter().filter(|p| p.ckpts > 0).map(|p| p.pause_p50_ms)),
            if w.is_empty() {
                "-".into()
            } else {
                w.iter()
                    .map(|p| p.unreleased.to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            },
            range(rs.iter().filter_map(|r| r.to_promoted_ms)),
            range(rs.iter().filter_map(|r| r.to_reply_ms)),
        ));
    }
    out
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn verdicts_and_timings_parse() {
        let v = "bennu-verdict 2\nverdict FAIL\nreason reply-timeout seq 13: x\nreason missing-id a:12\nacks 12\n";
        assert_eq!(verdict_codes(v), "FAIL reply-timeout missing-id");
        assert_eq!(
            verdict_codes("bennu-verdict 2\nverdict PASS\nacks 3\n"),
            "PASS"
        );
        let t = "fault-to-promoted-rarp-ms 66.3\nfault-to-next-reply-ms 228.5\nfault-to-reemitted-ms none\n";
        assert_eq!(timing_ms(t, "fault-to-promoted-rarp-ms"), Some(66.3));
        assert_eq!(timing_ms(t, "fault-to-reemitted-ms"), None);
        assert_eq!(timing_ms(t, "fault-to-promoted"), None);
    }
}

/// The step-timing table (TASK-0153), one row per scenario whose runs
/// logged their steps: how many outages, their measured length (min of
/// the lower bounds .. max of the upper bounds), the slowest step apply,
/// and how many steps took over [`SLOW_STEP_MS`]. Pure.
pub fn steps_table(runs: &[Run]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for r in runs.iter().filter(|r| !r.steps.is_empty()) {
        if !names.contains(&r.scenario.as_str()) {
            names.push(&r.scenario);
        }
    }
    if names.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "| scenario | runs | steps | outages | outage ms (measured) | step apply max ms | steps over 5 ms |\n\
         |---|---|---|---|---|---|---|\n",
    );
    for n in names {
        let rs: Vec<&Run> = runs.iter().filter(|r| r.scenario == n).collect();
        let steps: Vec<&Applied> = rs.iter().flat_map(|r| &r.steps).collect();
        let outs: Vec<(f64, f64)> = rs.iter().flat_map(|r| outages(&r.steps)).collect();
        let lo = outs.iter().map(|o| o.0).fold(f64::INFINITY, f64::min);
        let hi = outs.iter().map(|o| o.1).fold(0.0, f64::max);
        let max_apply = steps.iter().map(|s| s.apply_ms()).fold(0.0, f64::max);
        let slow = steps.iter().filter(|s| s.apply_ms() > SLOW_STEP_MS).count();
        out.push_str(&format!(
            "| {n} | {} | {} | {} | {} | {max_apply:.3} | {slow} |\n",
            rs.len(),
            steps.len(),
            outs.len(),
            if outs.is_empty() {
                "-".to_string()
            } else {
                format!("{lo:.1}..{hi:.1}")
            },
        ));
    }
    out
}

#[cfg(test)]
mod step_tests {
    use super::*;

    #[test]
    fn steps_parse_and_outages_are_bounded_by_both_stamps() {
        let log = format!(
            "1 note seed 1\n10 weather primary-repl down after-ack 9\n11 note {}\n\
             20000000 weather primary-repl up\n20000001 note {}\n",
            render_step_note("down", 5, 10),
            render_step_note("up", 19_000_000, 20_000_000)
        );
        let s = applied(&log);
        assert_eq!(
            s,
            [
                Applied {
                    label: "down".into(),
                    before: 5,
                    after: 10
                },
                Applied {
                    label: "up".into(),
                    before: 19_000_000,
                    after: 20_000_000
                },
            ]
        );
        assert_eq!(outages(&s), [(18.99999, 19.999995)]);
        let run = |steps| Run {
            scenario: "weather-outage-20".into(),
            verdict: "PASS".into(),
            window: None,
            to_promoted_ms: None,
            to_reply_ms: None,
            steps,
        };
        let t = steps_table(&[run(s), run(vec![])]);
        assert!(
            t.contains("| weather-outage-20 | 2 | 2 | 1 | 19.0..20.0 | 1.000 | 0 |"),
            "{t}"
        );
        assert_eq!(steps_table(&[run(vec![])]), "");
    }
}
