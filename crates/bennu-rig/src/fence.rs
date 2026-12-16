//! Witness and fence journeys (TASK-0066, PRD milestone 4): at most one
//! node serves under a partition. The shipping path (`poc-c-production`:
//! fused cuts, delta device state, the standby's detector), plus a witness
//! (`witness.rs`) in the witness namespace and a fence agent in the switch
//! namespace. The standby's detector, on lost heartbeats, claims term 2
//! from the witness carrying term 1 while it still applies; the witness,
//! which hears the primary's heartbeats too, grants only if it has not
//! heard the primary for the timeout either, and only after the fence
//! agent cut the primary's switch ports. On the grant the standby stops
//! acking for good and promotes. The primary keeps running: the authority change
//! is the `fence primary` line, the fault the triggered `link-down`.
//!
//! Both nodes run the node agent (`node.rs`, TASK-0137) from configs the
//! rig writes (`nodes.rs`): the rig starts the witness first, then the
//! standby's node, then the primary's; a case's plants and settings go
//! into the configs. The rejoin journeys keep the rig's own assembly
//! ([`start_legacy`]).
//!
//! - `fence-partition`: the replication and witness links are cut on ack K. Detect,
//!   fence, grant, promote; PASS. Then the witness is killed (-9) and
//!   restarted and must refuse a second term 2 (`witness-restart`); its
//!   state is on the run directory's file system, not a tmpfs (TASK-0094).
//! - `fence-grant-before-fence`: planted witness, grants first and fences
//!   [`crate::witness::PLANT_FENCE_DELAY`] later: the standby's RARP
//!   precedes the fence, FAIL `promoted-before-kill`.
//! - `fence-promote-without-grant`: planted standby, promotes first and
//!   claims after: its RARP precedes the fence, FAIL `promoted-before-kill`.
//! - `fence-delayed-ack`: the in-flight ack the fence exists for. The
//!   client holds after ack K; what the replication link carries
//!   toward the primary but bare TCP acks is delayed [`ACK_DELAY`] (far above the detection
//!   timeout); the client sends its last transaction; once the standby
//!   committed (and acked) the batch holding its reply, the replication
//!   link is cut. The ack, already in the delay queue, still reaches the
//!   primary after the standby promoted, and the primary releases the
//!   reply. With the fence the primary's uplink is cut by then: PASS, its
//!   late frames undelivered. `-no-fence`: the planted agent cuts nothing,
//!   the late frames are delivered: FAIL `two-emitters primary standby`.
//! - `partition-old-primary-returns-late-ack` (TASK-0158): `fence-delayed-ack`
//!   plus the fenced old primary's links restored after the promotion,
//!   before its delayed ack arrives; its sole claim is held off past the
//!   ack. The ack waited far past the holder timeout: it reads the lease,
//!   finds the standby's term and ends lost-lease, releasing nothing:
//!   PASS. `-any`: planted, it releases on the ack: two emitters.
//! - `fence-standby-killed`: the standby's power is pulled on ack K. The
//!   primary holds its output until its batch waited `--unprotected-after`,
//!   is granted term 2 as sole holder and serves on unprotected (PRD
//!   decision 15). A kept run, primary serves: PASS; the rig checks no
//!   output before the grant ([`sole_check`]).
//! - `fence-receiver-killed` (TASK-0157): the standby's receiver process
//!   is killed on ack K, its links up: the stream ends with a FIN or RST.
//!   The primary logs `standby-lost`, is granted term 2 at once and serves
//!   on; checked as `fence-standby-killed`. `-exit`: planted supervisor
//!   that ends on the stream error, holding: an outage.
//! - `fence-witness-unreachable`: both witness links are cut, then
//!   the replication link on ack K; the primary cannot go sole either. The standby detects, cannot claim, and
//!   does not promote (it would go on applying, but nothing arrives); an outage, FAIL `reply-timeout`; the rig checks the
//!   standby never emitted and never promoted.
//! - `partition-*` (TASK-0067, the partition matrix): the primary killed,
//!   its QEMU dead under a live supervisor, its client link cut, the
//!   witness killed, the primary's witness link cut, and the fenced old
//!   primary returning after the promotion. Cases where the primary keeps
//!   authority are kept runs, judged from their fault.
//! - `partition-client-cut` (TASK-0132): the primary's uplink unplugged
//!   (carrier gone). Its supervisor steps down after
//!   [`crate::uplink::UPLINK_DOWN`] and says so in its heartbeats
//!   (TASK-0183): claim at once (uplink up),
//!   fence, grant, promote. `-standby-down`: planted, the standby's uplink
//!   unplugged and the primary's supervisor stepping down with its own
//!   uplink up (`--plant false-uplink-down`): the witness refuses every
//!   claim (`uplink-down`), the standby keeps acking, the primary serves.

use std::fs;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::Path;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::manifest::{Expect, Manifest};
use bennu_harness::rig_log::RigEvent;

use crate::capture::Seen;
use crate::checkpoint::EpochRecord;
use crate::poc::{
    DETECT_PROMOTE_TIMEOUT, DETECT_TIMEOUT_MS, Emitter, POLL, RAM, SUPERVISOR_TIMEOUT, SupArgs,
    Supervisor, detected_promotion, epoch_records, heartbeat_addr, install_gate, judge_gate,
    observe_promotion, probe_addr, read, read_receiver_log, rig_did_not_promote, start_receiver,
    start_resident, start_supervisor, wait_receiver_line,
};
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{
    HoldAt, JOURNEY_EXPECTED, POSITIVE_REPLY_TIMEOUT_MS, ensure, fresh_nonce, harness,
    journey_case, journey_setup_with, judge_journey, query_node, say, spawn_journey_client,
    wait_kill_ack,
};
use crate::topology::{self as topo, GUEST_IP, GUEST_MAC, PRIMARY, STANDBY, WITNESS};
use crate::witness::{self, WITNESS_PORT};

/// What a fence journey does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Partition,
    GrantBeforeFence,
    /// Planted standby, as `Partition`: its detector promotes first and
    /// claims after (`--plant promote-before-grant`).
    PromoteBeforeGrant,
    DelayedAck {
        fence: bool,
    },
    /// TASK-0158: `DelayedAck` with the fence, and the fenced old
    /// primary's links restored once the standby promoted, before the
    /// delayed ack arrives (`--unprotected-after` 5 s keeps its own sole
    /// claim out of the way). The ack waited far past the holder timeout:
    /// the old primary reads the lease, finds the standby's term and ends
    /// lost-lease, releasing nothing. `any`: planted supervisor that
    /// releases on any ack (`--plant release-on-any-ack`): two emitters.
    ReturnsLateAck {
        any: bool,
    },
    /// `unprotected`: planted, the primary releases without acks once the
    /// standby is gone (`--plant early-release`, armed before the kill):
    /// the outage check must catch it.
    StandbyKilled {
        unprotected: bool,
    },
    /// TASK-0157: the standby's receiver process is killed on ack K, its
    /// links up: the stream ends with a FIN or RST, not silence. The
    /// primary takes the sole path at once and serves on. `exit`:
    /// planted supervisor that ends on the stream error instead
    /// (`--plant exit-on-stream-error`): nobody serves.
    ReceiverKilled {
        exit: bool,
    },
    WitnessUnreachable,
    /// Pull the power as the network sees it: every link of the primary
    /// is cut in one batch on ack K (its QEMU keeps running, cut off).
    /// Detect, fence (the agent cuts the links again), grant, promote.
    Isolate,
    /// Partition matrix (TASK-0067). The primary's power pulled as a
    /// detection run pulls it (QEMU frozen, kill stamped, links cut).
    PrimaryKilled,
    /// The primary's QEMU dies, its supervisor, kernel and links live.
    QemuDies,
    /// TASK-0133, planted: on ack K the primary's supervisor says QEMU
    /// is gone while it runs (`--plant false-qemu-gone`). The standby
    /// claims at once; the witness fences the live primary before its
    /// grant: promoted, one emitter.
    FalseQemuGone,
    /// TASK-0132: the primary's client link unplugged. Its supervisor
    /// steps down; the standby, uplink up, is granted and promoted.
    ClientCut,
    /// TASK-0132, planted: the standby's uplink unplugged, and the
    /// primary's supervisor steps down while its own works (`--plant
    /// false-uplink-down`). The witness refuses the standby's claims
    /// (uplink down): no promotion, the primary keeps serving.
    StandbyUplinkDown,
    /// The witness process killed: the primary keeps serving.
    WitnessKilled,
    /// The primary's witness link cut: the primary never talks to the
    /// witness, so nothing happens.
    PrimaryWitnessCut,
    /// As `Partition`; once the standby promoted, every link of the
    /// fenced old primary is restored while the client runs on.
    /// `open`: planted supervisor that opens its gate without the
    /// witness's grant (`--plant open-without-grant`, TASK-0136): its
    /// guest's frames follow the promoted standby's, two emitters.
    OldPrimaryReturns {
        open: bool,
    },
    /// Network weather on the replication link (TASK-0128, `weather.rs`):
    /// the scenario's schedule starts on ack K (its first step the
    /// fault); `failover` is what its case declares.
    Weather {
        failover: bool,
    },
    /// A hung process on a live primary: one of its processes is frozen
    /// (SIGSTOP) on ack K, its links stay up and its kernel answers the
    /// probe. Detect by progress (`detect.rs`), fence, grant, promote.
    Freeze(Frozen),
    /// TASK-0136: the data band of the replication link goes down on ack
    /// [`WEATHER_EARLY_ACK`] (heartbeats pass, so the standby never
    /// times out); the primary goes sole under term 2 and serves on; the
    /// witness is restarted; the primary is killed on ack K. The stale
    /// standby claims term 2 carrying 1, is refused stale-term and exits
    /// non-zero: nobody serves (an outage). `adopt`: planted standby that
    /// takes the lease's term instead (`--plant adopt-term`), granted and
    /// promoted on its old generation.
    StaleKilled {
        adopt: bool,
    },
    /// TASK-0169: a failed self-check. The supervisor's output trigger is
    /// blinded on ack K (`--plant blind-trigger`, armed): the held reply is
    /// never cut and the stall watchdog fires. The primary degrades: the
    /// witness's sole grant, the gate open, `degraded` in its status, and
    /// it serves on. `never` (`--unprotected-after never`): it ends
    /// holding instead, as before; its node ends and the standby takes
    /// over: declared as the degrade, it must fail.
    SelfCheck {
        never: bool,
    },
    /// TASK-0136: the replication link alone cut for good on ack K, both
    /// nodes and the witness up: the standby's claims are refused (the
    /// witness hears the primary), the primary goes sole and serves on,
    /// and the standby's next claim is refused stale-term (it ends).
    ReplCut,
}

/// What a case's manifest declares before the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// The standby is promoted, emits and serves.
    Promoted,
    /// The primary keeps authority and serves (a kept run).
    PrimaryServes,
    /// The primary keeps authority, holds its output, nobody serves.
    Outage,
}

impl Case {
    fn outcome(self) -> Outcome {
        match self {
            Case::WitnessUnreachable | Case::StaleKilled { .. } => Outcome::Outage,
            Case::StandbyKilled { .. }
            | Case::ReceiverKilled { .. }
            | Case::SelfCheck { .. }
            | Case::ReplCut
            | Case::WitnessKilled
            | Case::PrimaryWitnessCut
            | Case::StandbyUplinkDown
            | Case::Weather { failover: false } => Outcome::PrimaryServes,
            _ => Outcome::Promoted,
        }
    }
}

/// The primary's process a freeze journey stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frozen {
    /// QEMU: the supervisor keeps sending heartbeats, which report QEMU's
    /// QEMU stalled on its liveness query (`detect::Cause::QemuStalled`).
    Qemu,
    /// The supervisor: both heartbeats stop while the kernel answers the
    /// probe; at the silent bound the standby asks the witness, which has
    /// not heard the primary either (`detect::Cause::SilentBound`).
    Supervisor,
}

impl Frozen {
    fn word(self) -> &'static str {
        match self {
            Frozen::Qemu => "qemu",
            Frozen::Supervisor => "supervisor",
        }
    }

    /// The detection cause the standby must log, and the bound on fault
    /// -> detected it is stated with: the stall or silence bound plus
    /// what the detector adds on top (QEMU: a period until a liveness
    /// query is outstanding, one until the first sample without progress,
    /// one until the heartbeat that reports the stall; supervisor: the
    /// timeout's granularity and the probe's deadline).
    fn expected(self) -> (crate::detect::Cause, Duration) {
        let period = Duration::from_millis(crate::poc::HEARTBEAT_MS);
        match self {
            Frozen::Qemu => (
                crate::detect::Cause::QemuStalled,
                crate::detect::QEMU_STALL + period * 3,
            ),
            Frozen::Supervisor => (
                crate::detect::Cause::SilentBound,
                crate::detect::SILENT_BOUND
                    + Duration::from_millis(DETECT_TIMEOUT_MS)
                    + crate::detect::PROBE_DEADLINE,
            ),
        }
    }
}

/// What a loaded host may add to a freeze's stated detection bound before
/// the journey fails: it is a check of the mechanism, not a latency gate.
const FREEZE_SLACK: Duration = Duration::from_millis(150);

/// PoC-J (`journal.rs`) in a fence journey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Journal {
    #[default]
    Off,
    /// The client's frames are mirrored to the standby and journaled; the
    /// batches carry their held frames; after the grant and promotion the
    /// standby re-emits and injects.
    On,
    /// Planted, as `On`: armed after ack K-2, the standby re-emits the
    /// next committed batch's frames at once, before its ack: a second
    /// emitter while the primary serves.
    EarlyReemit,
}

/// What a fence journey varies besides its [`Case`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Opts {
    pub journal: Journal,
    /// The scenario whose `journey.expected` line judges the run (`None`:
    /// the scenario's own).
    pub case: Option<&'static str>,
    pub knobs: crate::qemu::Knobs,
    /// The client ack the fault fires on (`None`: the seed's).
    pub kill_after_ack: Option<u64>,
    /// Eval runs: `(candidate, workload)`; also writes `poc` and `measure`
    /// for `bennu-rig eval-report`.
    pub eval: Option<(&'static str, &'static str)>,
    /// The control: the client's `rto_min`, ms (`None`: the kernel's).
    pub client_rto_min_ms: Option<u32>,
    /// PoC-H: `--pages` (`None`: raw).
    pub pages: Option<&'static str>,
    /// A shaped replication link, replacing the seed's drawn delay.
    pub link: Option<crate::schedule::Netem>,
    /// PoC-G: `--inflight` of the supervisor and the journal's replay bound.
    pub inflight: Option<u64>,
    /// Before the fault, on ack ceil(K/2): cut the replication link for
    /// [`BLIP`], so the standby's timeout passes while the witness still
    /// hears the primary and refuses the claim; the standby must go on
    /// applying and later promote a newer generation (TASK-0112,
    /// TASK-0150: the refusal comes before acks stop).
    pub blip_first: bool,
    /// `--live-seed N` (TASK-0127; `None`: the first cut reads all RAM).
    pub live_seed: Option<u8>,
    /// TASK-0138: standby losses and re-protections before the fault.
    pub reprotect: Option<crate::reprotect::Reprotect>,
    /// TASK-0116: after the journey, the old primary rejoins
    /// (`rejoin.rs`); the standby keeps its promoted generation for that.
    pub rejoin: Option<crate::rejoin::Mode>,
    /// TASK-0141: the replication path through WireGuard ([`crate::tunnel`]).
    pub wg: bool,
}

/// The replication outage of [`Opts::blip_first`]: past the 50 ms
/// detection timeout.
const BLIP: Duration = Duration::from_millis(100);

/// `pocj-*` scenarios: PoC-J on the isolated primary. Pure.
pub fn parse_pocj(scenario: &str) -> Result<Opts> {
    let journal = match scenario {
        "pocj-isolate" | "pocj-isolate-rto5" | "pocj-refused-isolate" => Journal::On,
        "pocj-early-reemit" => Journal::EarlyReemit,
        "fence-isolate" | "fence-isolate-rto5" => Journal::Off,
        _ => return Err(format!("{scenario}: not a PoC-J scenario")),
    };
    Ok(Opts {
        journal,
        case: Some(if journal == Journal::EarlyReemit {
            "pocj-early-reemit"
        } else {
            "pocj-isolate"
        }),
        client_rto_min_ms: scenario.ends_with("-rto5").then_some(RTO_MIN_CONTROL_MS),
        blip_first: scenario == "pocj-refused-isolate",
        ..Opts::default()
    })
}

/// The client's `rto_min` in the control runs: the failover time without
/// the client's retransmit floor, a measurement only.
pub const RTO_MIN_CONTROL_MS: u32 = 5;

/// The delayed-ack plant's least delay toward the primary, from the
/// standby's commit: far above the detection timeout and above fault ->
/// promoted (RARP). Measured fault -> RARP was well under 300 ms on a
/// loaded host. The rig releases the held ack no sooner, and never before
/// the query ended: a timer alone lost that race on a loaded host, and the
/// old primary's late frame then taught the switch the guest MAC on its
/// port, so the query went to it.
pub const ACK_DELAY: Duration = Duration::from_millis(1500);
/// The delayed-ack plant's quiet replication stream before the client's
/// last transaction: many times its RTO (50 ms floor), so slow start
/// after idle has shrunk the primary's window to its initial 10 segments
/// whatever the host load, and the batch (about 260 KB) needs the
/// standby's bare TCP acks to arrive whole. They pass the hold
/// ([`crate::rig::hold_toward_batch`]); held, the batch took
/// [`ACK_DELAY`] and the primary went sole first.
const ACK_DELAY_QUIET: Duration = Duration::from_millis(500);
/// The client's reply timeout in the outage cases: nothing answers, so
/// it only bounds the run.
const OUTAGE_REPLY_TIMEOUT_MS: u64 = 2000;
/// Grace after the standby's kill for an ack it sent just before: a
/// release in that window is the last acked epoch, not output without an
/// ack.
const OUTAGE_GRACE: Duration = Duration::from_millis(50);
/// Transactions after ack K in a `weather-*` ride-out run: the client
/// keeps the link busy for the whole schedule (about 2 s on a clear link,
/// longer under a low rate).
const WEATHER_TRANSACTIONS: u64 = 100;
/// The ack a `weather-*-kill` run starts its steady condition on, so it
/// holds for the acks before the kill on ack K.
const WEATHER_EARLY_ACK: u64 = 2;
/// Transactions after ack K in `partition-old-primary-returns`: at the
/// journey client's pace, about a second of traffic after the heal.
const RETURN_TRANSACTIONS: u64 = 60;
/// Bounds the planted old primary's gate opening after the heal: its
/// replication stream's next retransmit meets the standby's close.
const PLANT_OPEN_TIMEOUT: Duration = Duration::from_secs(15);
/// The run's emitter capture: a hard link to the first primary QEMU's
/// `filter-dump`, which outlives the node moving its VM directory.
const EMIT_LINK: &str = "emit-primary.pcap";
/// Lets frames released at the switch reach its capture.
const CAPTURE_SETTLE: Duration = Duration::from_millis(500);
/// The ack of the first standby loss in a `reprotect-*` journey.
const REPROTECT_FIRST_ACK: u64 = 12;
/// Transactions after the kill in a `reprotect-*` journey.
const REPROTECT_TRANSACTIONS: u64 = 40;
/// The term the primary serves under from the start (the witness's
/// initial lease).
pub(crate) const FIRST_TERM: u64 = 1;

pub fn run(out: &Path, seed: u64, scenario: &str, case: Case) -> Result<()> {
    run_with(out, seed, scenario, case, Opts::default())
}

pub fn run_with(out: &Path, seed: u64, scenario: &str, case: Case, opts: Opts) -> Result<()> {
    let want = journey_case(JOURNEY_EXPECTED, opts.case.unwrap_or(scenario))?;
    let journal = opts.journal != Journal::Off;
    let outage = case.outcome() == Outcome::Outage;
    let reply_timeout_ms = if outage {
        OUTAGE_REPLY_TIMEOUT_MS
    } else {
        POSITIVE_REPLY_TIMEOUT_MS
    };
    let delayed = matches!(case, Case::DelayedAck { .. } | Case::ReturnsLateAck { .. });
    // An outage case declares that the primary emits nothing after the
    // fault, so no reply may be in flight at it: the client holds after
    // ack K and is released once the fault took effect (otherwise an ack
    // that crossed just before the cut releases one more epoch after it).
    // Re-protection (TASK-0138): the client parks at the kill until the
    // cycles before it are done.
    // A node that serves through the checker's reference instant can have
    // a reply in flight at it: its frame captured just before, the
    // client's ack just after, read as INVALID ack-before-reply-frame.
    // Exposed: a plant whose standby serves before the fence (the fence
    // lands at any phase of its replies), and every kept run whose primary
    // serves on through its fault (a reply crosses whenever the rig is
    // slow to fire it). The client holds after ack K and is released once
    // the reference instant is logged: the fence, or the fault (weather:
    // its first step, so the client runs through the condition).
    let fence_late = matches!(case, Case::GrantBeforeFence | Case::PromoteBeforeGrant);
    let serves_through = case.outcome() == Outcome::PrimaryServes;
    let hold = if delayed || outage || fence_late || serves_through || opts.reprotect.is_some() {
        HoldAt::KillAck
    } else {
        HoldAt::None
    };
    // `weather-*`: the case, and whether the primary is killed during it
    // (the steady condition then starts on ack WEATHER_EARLY_ACK and the
    // kill on ack K is the fault) with the release-on-send plant.
    let weather = match scenario.strip_prefix("weather-") {
        Some(_) => {
            let (name, kill, plant) = crate::weather::parse_scenario(scenario)?;
            Some((name, crate::weather::case(name, seed)?, kill, plant))
        }
        None => None,
    };
    let sched = journey_setup_with(out, seed, scenario, reply_timeout_ms, hold, |s| {
        if let Some((_, c, kill, _)) = &weather {
            // The schedule shapes the link from clear: no drawn delay.
            s.repl_netem = crate::schedule::Netem::default();
            if !kill {
                s.transactions = s.kill_after_ack + c.transactions.unwrap_or(WEATHER_TRANSACTIONS);
            }
        }
        if delayed {
            // The transaction after K is the one whose ack is delayed, and
            // the last: nothing the client sends later can meet the
            // primary's late release.
            s.transactions = s.kill_after_ack + 1;
        }
        if let Some(k) = opts.kill_after_ack {
            s.transactions = k + (s.transactions - s.kill_after_ack);
            s.kill_after_ack = k;
        }
        if let Some(l) = opts.link {
            s.repl_netem = l;
        }
        if matches!(case, Case::StaleKilled { .. }) {
            // No drawn link blips: a witness link still cut when the data
            // band goes down would keep the primary from going sole, and
            // its restore waits for acks that never come.
            s.faults.clear();
        }
        if matches!(case, Case::OldPrimaryReturns { .. }) {
            // The client runs on well past the heal, so a returning
            // primary that emits meets its traffic.
            s.transactions = s.kill_after_ack + RETURN_TRANSACTIONS;
        }
        if opts.reprotect.is_some() {
            // No drawn link blips: they would meet the cycles' standby
            // losses and sole claims. The kill comes after the cycles.
            s.faults.clear();
            s.transactions = crate::reprotect::KILL_ACK + REPROTECT_TRANSACTIONS;
            s.kill_after_ack = crate::reprotect::KILL_ACK;
        }
    })?;
    let mut rig = Rig::build(out)?;
    if opts.wg {
        crate::tunnel::up(&mut rig)?;
    }
    if let Some(ms) = opts.client_rto_min_ms {
        rig.client_rto_min(ms)?;
    }
    let harness = harness(&rig)?;
    let ram_tmpfs = opts.knobs.machine.tmpfs_size();
    let primary_ram = rig.mount_tmpfs_sized("primary-ram", &ram_tmpfs)?;
    let standby_ram = rig.mount_tmpfs_sized("standby-ram", &ram_tmpfs)?;
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    let knobs = opts.knobs;
    let protected = protection_expected(case, weather.as_ref().map(|w| (&w.1, w.3)));
    let manifest = fence_manifest(out, &harness, &sched, case, protected)?;
    if weather.is_some() {
        // Both bands installed, clear, for the steps to change.
        rig.shape(crate::weather::LINK, sched.repl_netem)?;
        rig.weather_ready(crate::weather::LINK)?;
    } else if sched.repl_netem.rate_mbit.is_some() {
        rig.shape("primary-repl", sched.repl_netem)?;
    } else if sched.repl_netem.delay_us > 0 {
        rig.netem("primary-repl", sched.repl_netem.delay_us)?;
    }
    // The witness first: a node takes its role from the witness's lease.
    let agent = rig.start_fence_agent(case == Case::DelayedAck { fence: false })?;
    let witness_at = witness_addr();
    let plant = if case == Case::GrantBeforeFence {
        Some("grant-before-fence")
    } else if weather
        .as_ref()
        .is_some_and(|w| w.3 == Some(crate::weather::Plant::GrantOnClaim))
    {
        Some("grant-on-claim")
    } else {
        None
    };
    if case == Case::Partition {
        // TASK-0094: the journey that kill -9s and restarts the witness
        // keeps its lease on the run directory's own file system (a
        // synced write, as a deployed witness's), not a tmpfs.
        let d = out.join("witness-state");
        fs::create_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    } else {
        rig.mount_tmpfs("witness-state")?;
    }
    let mut wit = start_witness(&mut rig, out, witness_at, agent, plant, "")?;
    log_lease(&mut rig, out)?;
    if journal {
        // The receiver opens the journal link when it starts.
        rig.start_journal_mirror()?;
    }
    let generation = standby_ram.join(crate::rejoin::GENERATION);
    let mut nodes = NodeOpts::of(case, &opts, weather.as_ref().and_then(|w| w.3));
    if weather.is_some() {
        // The weather report reads the queue's waterlevel (queue.log).
        nodes
            .supervise
            .extend(["--waterlevel".into(), "yes".into()]);
    }
    let started = match opts.rejoin {
        Some(mode) => start_legacy(
            &mut rig,
            out,
            (&primary_ram, &standby_ram),
            knobs,
            mode,
            &generation,
        )?,
        None => nodes.start(&mut rig, out, (&primary_ram, &standby_ram), knobs)?,
    };
    let Started {
        boot,
        install_t,
        emitter,
        resident_t,
        mut recv,
        mut sup,
        first,
    } = started;
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "seed {seed}, {scenario}: guest booted on {PRIMARY} in {} ms; witness at \
             {witness_at} (lease term {FIRST_TERM} holder {PRIMARY}), fence agent at {agent}; \
             first checkpoint stored: {first}",
            boot.as_millis()
        ),
    })?;
    let release = out.join("client-release");
    let mut client = spawn_journey_client(
        &mut rig,
        &harness,
        out,
        &manifest,
        &sched,
        reply_timeout_ms,
        hold.ack(&sched).map(|a| (a, release.as_path())),
    )?;
    let mut rest = sched.clone();
    if opts.journal == Journal::EarlyReemit {
        // Armed with acks still to come, so the primary releases again
        // after the standby's planted frames (A, B, A on the wire).
        let mut pre = sched.clone();
        pre.kill_after_ack = sched.kill_after_ack.saturating_sub(2).max(1);
        if let Err(e) = wait_kill_ack(&mut rig, &mut client, out, &pre) {
            return Err(sup.explain(e));
        }
        crate::poc::arm_node_receiver(&mut recv, out, "early-reemit")?;
        rest.faults.retain(|f| f.after_ack > pre.kill_after_ack);
        say(&format!(
            "{scenario}: early re-emission armed after ack {}",
            pre.kill_after_ack
        ));
    }
    let blip_t = if opts.blip_first {
        let mut pre = sched.clone();
        pre.kill_after_ack = sched.kill_after_ack.div_ceil(2);
        if let Err(e) = wait_kill_ack(&mut rig, &mut client, out, &pre) {
            return Err(sup.explain(e));
        }
        rest.faults.retain(|f| f.after_ack > pre.kill_after_ack);
        let t = rig.cut("primary-repl")?;
        thread::sleep(BLIP);
        rig.restore("primary-repl")?;
        say(&format!(
            "{scenario}: replication link cut {} ms after ack {}",
            BLIP.as_millis(),
            pre.kill_after_ack
        ));
        Some(t)
    } else {
        None
    };
    if let Some((name, c, true, _)) = &weather {
        // The condition holds before the kill and during it.
        let mut pre = sched.clone();
        pre.kill_after_ack = WEATHER_EARLY_ACK;
        if let Err(e) = wait_kill_ack(&mut rig, &mut client, out, &pre) {
            return Err(sup.explain(e));
        }
        rest.faults.retain(|f| f.after_ack > pre.kill_after_ack);
        if c.steps.iter().any(|s| s.at_ms != 0) {
            return Err(format!(
                "{scenario}: weather '{name}' is not steady: no -kill variant"
            ));
        }
        for st in &c.steps {
            rig.weather(crate::weather::LINK, st, None)?;
        }
        write_new(
            &out.join("weather"),
            &crate::weather::render(name, c, WEATHER_EARLY_ACK, true),
        )?;
        if matches!(case, Case::StaleKilled { .. }) {
            stale_setup(&mut rig, out, &mut sup, &mut wit, witness_at, agent)?;
        }
    }
    let cycles = match opts.reprotect {
        Some(r) => {
            let c = crate::reprotect::run(
                &mut rig,
                out,
                &mut client,
                &mut sup,
                &mut recv,
                &standby_file,
                r,
                REPROTECT_FIRST_ACK,
            )
            .map_err(|e| sup.explain(e))?;
            if r.stale_hello {
                // The plant's verdict is the refusal, checked in the cycle.
                let _ = client.kill();
                let st = sup.end()?;
                say(&format!("{scenario}: supervisor {st}"));
                return Ok(());
            }
            c
        }
        None => Vec::new(),
    };
    let trigger = match wait_kill_ack(&mut rig, &mut client, out, &rest) {
        Ok(a) => a,
        Err(e) => return Err(sup.explain(e)),
    };
    // TASK-0142: the operator's view before the standby is lost.
    let watch_status = matches!(
        case,
        Case::StandbyKilled { unprotected: false } | Case::ReceiverKilled { exit: false }
    );
    let status_before = if watch_status {
        Some(status_cmd(&rig, out)?)
    } else {
        None
    };
    // The fault, on ack K.
    // The delayed-ack plant's epoch and when the standby committed it.
    let mut delayed: Option<(u64, Instant)> = None;
    let fault_t = match case {
        Case::Partition
        | Case::GrantBeforeFence
        | Case::PromoteBeforeGrant
        | Case::OldPrimaryReturns { .. } => rig.cut_all_on_ack(&partition_links(), trigger.seq)?,
        Case::PrimaryKilled | Case::StaleKilled { .. } => {
            rig.kill_node_frozen(PRIMARY, Some(trigger.seq))?
        }
        Case::Weather { .. } => {
            let (name, c, _, _) = weather
                .as_ref()
                .ok_or("Case::Weather needs a weather-* scenario")?;
            write_new(
                &out.join("weather"),
                &crate::weather::render(name, c, trigger.seq, false),
            )?;
            apply_weather(
                &mut rig,
                &c.steps,
                trigger.seq,
                serves_through.then_some(release.as_path()),
            )?
        }
        Case::QemuDies => rig.kill_qemu_only(PRIMARY, trigger.seq)?,
        Case::ClientCut => rig.unplug("primary-up", Some(trigger.seq))?,
        Case::StandbyUplinkDown => {
            rig.unplug("standby-up", None)?;
            // The trigger line: the plant, armed right after.
            let t = rig.planted_on_ack(
                &format!("{PRIMARY}-supervisor"),
                "false-uplink-down",
                trigger.seq,
            )?;
            sup.arm("false-uplink-down")?;
            t
        }
        Case::ReplCut => rig.cut_on_ack("primary-repl", trigger.seq)?,
        Case::PrimaryWitnessCut => rig.cut_on_ack("primary-wit", trigger.seq)?,
        Case::WitnessKilled => {
            let t = rig.event(|t| RigEvent::Kill {
                t,
                node: WITNESS.into(),
                after_ack: Some(trigger.seq),
            })?;
            wit.0
                .kill()
                .and_then(|()| wit.0.wait().map(drop))
                .map_err(|e| format!("kill witness: {e}"))?;
            rig.event(|t| RigEvent::Dead {
                t,
                node: WITNESS.into(),
            })?;
            t
        }
        Case::Isolate => rig.cut_all_on_ack(&topo::links_of(PRIMARY), trigger.seq)?,
        Case::Freeze(what) => {
            let pid = match what {
                Frozen::Qemu => rig.qemu_pid(PRIMARY)?,
                Frozen::Supervisor => {
                    crate::node::last_pid(&crate::nodes::log(out, PRIMARY)?, "supervisor")
                        .ok_or("node-primary.log: no supervisor pid")?
                }
            };
            rig.freeze_on_ack(&format!("{PRIMARY}-{}", what.word()), pid, trigger.seq)?
        }
        Case::WitnessUnreachable => {
            // Neither node reaches the witness: the standby cannot claim,
            // the primary cannot go sole (PRD decision 15: it holds).
            rig.cut("standby-wit")?;
            rig.cut("primary-wit")?;
            rig.cut_on_ack("primary-repl", trigger.seq)?
        }
        Case::StandbyKilled { unprotected } => {
            if unprotected {
                // From the next cut on, epochs leave unshipped: what a
                // primary that degrades to unprotected would emit.
                sup.arm("early-release")?;
            }
            // Power pulled: links first, so no RST from the dying
            // receiver tells the primary; its ack read just waits.
            let t = rig.kill_node(STANDBY, Some(trigger.seq))?;
            crate::rig::stop_tree(recv.child()).map_err(|e| format!("standby node: {e}"))?;
            t
        }
        Case::FalseQemuGone => {
            // Stamped first: nothing the plant causes can precede the fault.
            let t = rig.planted_on_ack(
                &format!("{PRIMARY}-supervisor"),
                "false-qemu-gone",
                trigger.seq,
            )?;
            sup.arm("false-qemu-gone")?;
            t
        }
        Case::SelfCheck { .. } => {
            sup.arm("blind-trigger")?;
            rig.planted_on_ack(
                &format!("{PRIMARY}-supervisor"),
                "blind-trigger",
                trigger.seq,
            )?
        }
        Case::ReceiverKilled { .. } => {
            let t = crate::reprotect::kill_receiver(&mut rig, out, &mut recv, Some(trigger.seq))?;
            say(&format!(
                "{scenario}: the standby's node ended after its receiver"
            ));
            t
        }
        Case::DelayedAck { .. } | Case::ReturnsLateAck { .. } => {
            let (e, committed_at, t) = delay_then_partition(&mut rig, out, &release, trigger.seq)?;
            delayed = Some((e, committed_at));
            t
        }
    };
    say(&format!(
        "{scenario}: fault on ack {} at {fault_t}",
        trigger.seq
    ));
    if serves_through && opts.reprotect.is_none() && !matches!(case, Case::Weather { .. }) {
        // Before the status check: going unprotected may need a held reply.
        write_new(&release, "released\n")?;
    } else if fence_late {
        let l = wait_log_line(out, "rig.log", "fence", DETECT_PROMOTE_TIMEOUT)?;
        say(&format!("{scenario}: client released after '{l}'"));
        write_new(&release, "released\n")?;
    }
    if let Some(before) = status_before {
        status_check(&rig, out, scenario, before, fault_t)?;
    }
    if outage || opts.reprotect.is_some() {
        write_new(&release, "released\n")?;
    }
    let promotes = case.outcome() == Outcome::Promoted;
    let promotion = if promotes {
        Some(detected_promotion(out, recv.child(), &standby_ram, false)?)
    } else {
        None
    };
    if case == (Case::OldPrimaryReturns { open: true }) {
        // The plant's client ends on the promoted standby, and the standby
        // is queried, before the heal: once the old primary emits, the
        // switch may send the client or the query to it, which adds a
        // varying count of missing IDs to the two emitters.
        let st = client.wait().map_err(|e| format!("client wait: {e}"))?;
        say(&format!("{scenario}: client {st} before the heal"));
        query_node(&mut rig, &harness, out, STANDBY, None)?;
    }
    if matches!(
        case,
        Case::OldPrimaryReturns { .. } | Case::ReturnsLateAck { .. }
    ) {
        // The fenced old primary comes back: every link restored while
        // the client runs on (its port cut by the fence included).
        for l in topo::links_of(PRIMARY) {
            rig.restore(&l)?;
        }
        say(&format!("{scenario}: old primary's links restored"));
        if case == (Case::OldPrimaryReturns { open: true }) {
            // Its replication stream ends on the heal (the standby closed it):
            // the planted supervisor opens its gate on that, not on a grant.
            let l = wait_log_line(
                out,
                "supervisor.log",
                "planted-open-without-grant",
                PLANT_OPEN_TIMEOUT,
            )?;
            say(&format!("{scenario}: supervisor {l}"));
            // What it released reaches the switch capture.
            thread::sleep(CAPTURE_SETTLE);
        }
    }
    if case == Case::WitnessUnreachable {
        // A claim was tried and failed; the detector holds, unpromoted.
        let l = wait_receiver_line(out, "claim-failed", DETECT_PROMOTE_TIMEOUT)?;
        say(&format!("{scenario}: receiver {l}"));
        ensure(
            recv.child()
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_none(),
            || "the receiver ended although the witness was unreachable".into(),
        )?;
    }
    let status = client.wait().map_err(|e| format!("client wait: {e}"))?;
    say(&format!("{scenario}: client {status}"));
    // The stale standby has claimed and ended by now (or, planted, promoted).
    let recv_exit = match case {
        Case::StaleKilled { adopt: false } => Some(wait_resync(out, STALE_EXIT_BOUND)?),
        Case::StaleKilled { adopt: true } => {
            wait_receiver_line(out, "self-promoted", STALE_EXIT_BOUND)?;
            None
        }
        _ => None,
    };
    if case == (Case::StaleKilled { adopt: true }) {
        // What the stale promoted standby holds, for the rig's own
        // missing-ID count (the manifest declares no serving node).
        crate::scenarios::query_node_to(
            &mut rig,
            &harness,
            &out.join("stale-query"),
            STANDBY,
            None,
        )?;
    }
    let serving = match case.outcome() {
        Outcome::Promoted => Some(STANDBY),
        Outcome::PrimaryServes => Some(PRIMARY),
        Outcome::Outage => None,
    };
    if let Some(node) = serving.filter(|_| case != (Case::OldPrimaryReturns { open: true })) {
        query_node(&mut rig, &harness, out, node, None)?;
    }
    // The delayed ack reaches the primary only now, after the query and at
    // least ACK_DELAY after the commit; the primary then releases the
    // reply: wait for that release before the captures stop, so its
    // frames are in the evidence.
    if let Some((_, committed_at)) = delayed {
        thread::sleep(ACK_DELAY.saturating_sub(committed_at.elapsed()));
        rig.release_toward_node("primary-repl")?;
    }
    let delayed_epoch = delayed.map(|(e, _)| e);
    let late = match (delayed_epoch, case) {
        (Some(e), Case::ReturnsLateAck { any: false }) => {
            lease_lost_check(out, e, ACK_DELAY * 4)?;
            None
        }
        (Some(e), _) => Some(wait_release(out, e, ACK_DELAY * 4)?),
        (None, _) => None,
    };
    // The lease once the client ended: with the first, it judges
    // `expect protected` (TASK-0154).
    log_lease(&mut rig, out)?;
    let seen = rig.stop_captures()?;
    rig.write_guest_frames(&seen, &[PRIMARY, STANDBY])?;
    // Logged whenever the standby announced itself, so the checker judges
    // a promotion no case expects too.
    let rarp = if promotes || crate::capture::first_rarp(&seen, GUEST_MAC, STANDBY, 0).is_some() {
        Some(observe_promotion(&mut rig, &seen)?)
    } else {
        None
    };
    // A detector still watching (a kept run) ends first: a supervisor
    // ended under it is a silence the witness confirms, so a fence would
    // follow the run into its rig log.
    crate::rig::stop_tree(recv.child()).map_err(|e| format!("end standby node: {e}"))?;
    let st = sup.end()?;
    say(&format!("{scenario}: supervisor {st}"));
    let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
    say(&format!(
        "{scenario}: gate oracle (information): exit {gate_exit:?}\n{gate_text}"
    ));
    if opts.reprotect.is_some_and(|r| r.same_epoch) {
        // Planted: the open let out the epoch the re-protected session's
        // first cut closes.
        ensure(
            gate_exit == Some(2) && gate_text.contains(": blocks go up by one"),
            || {
                format!(
                    "planted same-epoch switch: want gate oracle INVALID, a block of the epoch the open closed: {gate_text}"
                )
            },
        )?;
        say(&format!(
            "{scenario}: planted same-epoch switch caught by the gate oracle"
        ));
        crate::reprotect::report(out, &seen, &cycles, OUTAGE_GRACE)?;
    } else if opts.reprotect.is_some() {
        // Holding again after each re-protection is the point: the gate
        // oracle judges every session against its own standby's acks.
        ensure(gate_exit == Some(0), || format!("gate oracle: {gate_text}"))?;
        crate::reprotect::report(out, &seen, &cycles, OUTAGE_GRACE)?;
    }
    judge_journey(out, &harness, &want, serving.is_some())?;
    ensure(resident_t < fault_t, || {
        "the resident standby started after the fault".into()
    })?;
    let fence_t = crate::rig::fence_stamp(&read(out, "rig.log")?, PRIMARY);
    match case {
        Case::Partition
        | Case::OldPrimaryReturns { .. }
        | Case::QemuDies
        | Case::FalseQemuGone
        | Case::ClientCut
        | Case::PrimaryKilled
        | Case::Weather { failover: true }
        | Case::DelayedAck { fence: true }
        | Case::ReturnsLateAck { .. }
        | Case::Freeze(_) => {
            rig_did_not_promote(out)?;
            let f = fence_t.ok_or("no 'fence primary' in rig.log")?;
            let r = rarp.expect("promoted");
            ensure(f < r, || {
                format!("fence at {f}, RARP at {r}: not fenced first")
            })?;
        }
        Case::PromoteBeforeGrant => {
            // The plant bit for the right reason: the standby's RARP, before
            // the fence its own later claim led to.
            let verdict = read(out, "verdict")?;
            ensure(
                verdict
                    .lines()
                    .any(|l| l.starts_with("reason promoted-before-kill standby rarp at ")),
                || format!("verdict does not name the standby's early RARP:\n{verdict}"),
            )?;
            say(&format!(
                "{scenario}: promoted before its claim; the verdict names the RARP before the \
                 fence"
            ));
        }
        _ => {}
    }
    if let (Some(e), Some((released_t, acked_t))) = (delayed_epoch, late) {
        let f = fence_t.ok_or("no 'fence primary' in rig.log")?;
        let r = rarp.expect("promoted");
        // The plant bit: the primary got the ack and released after the
        // standby's RARP (and after the fence), and tried to send.
        let tried = primary_frames_after(&seen, released_t);
        ensure(acked_t > r && released_t > f && tried > 0, || {
            format!(
                "plant void: epoch {e} acked at {acked_t}, released at {released_t} with {tried} \
                 frame(s) after; RARP at {r}, fence at {f}"
            )
        })?;
        say(&format!(
            "{scenario}: the primary got the delayed ack of epoch {e} {} ms after the standby's \
             RARP and released {tried} frame(s) after the fence",
            (acked_t - r) / 1_000_000
        ));
    }
    if case == (Case::OldPrimaryReturns { open: true }) {
        // The plant bit: the old primary opened its gate on no grant; the
        // witness never named it sole.
        let sup_log = read(out, "supervisor.log")?;
        let wlog = read(out, "witness.log")?;
        ensure(
            sup_log.contains(" planted-open-without-grant ")
                && stamp_of(&wlog, "sole", PRIMARY).is_none(),
            || "plant void: no planted-open-without-grant, or a sole grant to the primary".into(),
        )?;
        say(&format!(
            "{scenario}: the old primary opened its gate without a grant"
        ));
    }
    match case {
        Case::StandbyKilled { unprotected: false }
        | Case::ReplCut
        | Case::ReceiverKilled { exit: false } => {
            sole_check(out, &seen, fault_t)?;
            if case == (Case::ReceiverKilled { exit: false }) {
                lost_then_sole(out)?;
            }
        }
        Case::SelfCheck { never: false } => {
            sole_check(out, &seen, fault_t)?;
            let log = read(out, "supervisor.log")?;
            let status = read(out, &format!("status-{PRIMARY}"))?;
            // Reported: the log line, and the status file until the next
            // standby's session starts (the plant fires once).
            let reported = status.contains("\nphase unprotected\n")
                && status.contains("\ndegraded stalled epoch ")
                || log.contains(" standby-connected ");
            ensure(log.contains(" self-check-failed ") && reported, || {
                format!("not degraded and reported: status:\n{status}")
            })?;
            say(&format!(
                "{scenario}: degraded and reported: {}",
                status.trim_end().replace('\n', "; ")
            ));
        }
        Case::SelfCheck { never: true } => {
            let log = read(out, "supervisor.log")?;
            ensure(
                !log.contains(" self-check-failed ") && !log.contains(" unprotected term "),
                || "--unprotected-after never: the supervisor degraded".into(),
            )?;
            say(&format!(
                "{scenario}: ended on the failed self-check, holding"
            ));
        }
        Case::ReceiverKilled { exit: true } => {
            let log = read(out, "supervisor.log")?;
            ensure(
                log.contains(" standby-lost ") && !log.contains(" unprotected term "),
                || "plant void: the supervisor did not end on the stream error".into(),
            )?;
            say(&format!(
                "{scenario}: the planted supervisor ended on the stream error, holding"
            ));
        }
        Case::StandbyKilled { unprotected: true } => match sole_check(out, &seen, fault_t) {
            Err(e) if e.contains("output before the grant") => {
                say(&format!("{scenario}: the sole check caught the plant: {e}"));
            }
            r => return Err(format!("plant not caught by the sole check: {r:?}")),
        },
        Case::StaleKilled { adopt } => stale_check(out, &seen, fault_t, recv_exit, adopt)?,
        Case::WitnessUnreachable => {
            outage_check(out, &seen, fault_t)?;
            let sup_log = read(out, "supervisor.log")?;
            ensure(
                !sup_log.contains(" unprotected ") && sup_log.contains(" sole-failed "),
                || "the primary went sole without a witness, or never asked".into(),
            )?;
            let log = read_receiver_log(out)?;
            let promoted = log.lines().any(|l| l.contains(" self-promoted "));
            let granted = log.lines().any(|l| l.contains(" granted "));
            let from_standby = seen
                .iter()
                .filter(|s| s.node == STANDBY && s.headers.src_mac == GUEST_MAC)
                .count();
            ensure(!promoted && !granted && from_standby == 0, || {
                format!(
                    "a standby without the witness promoted: self-promoted {promoted}, granted \
                     {granted}, {from_standby} guest frame(s) from {STANDBY}"
                )
            })?;
            say(&format!(
                "{scenario}: the standby detected, could not claim, and did not promote"
            ));
        }
        _ => {}
    }
    if let Case::Freeze(what) = case {
        freeze_check(out, scenario, what, fault_t)?;
    }
    if matches!(case, Case::QemuDies | Case::FalseQemuGone) {
        let bound = crate::timers::HOLDER_TIMEOUT + FREEZE_SLACK;
        notice_check(
            out,
            scenario,
            fault_t,
            crate::detect::Cause::QemuGone,
            bound,
        )?;
    }
    if case == Case::ClientCut {
        let bound = crate::timers::UPLINK_DOWN + FREEZE_SLACK;
        notice_check(
            out,
            scenario,
            fault_t,
            crate::detect::Cause::UplinkDown,
            bound,
        )?;
    }
    if matches!(case, Case::ClientCut | Case::StandbyUplinkDown) {
        uplink_check(out, scenario, case, fault_t)?;
    }
    if let Some(t) = blip_t {
        refused_then_promoted(out, scenario, t, fault_t)?;
    }
    // The standby's first guest frame after the fault: its RARP, or a
    // frame PoC-J re-emitted or the guest sent before the RARP.
    let first_standby = standby_frames_after(&seen, fault_t).first().copied();
    if case == Case::Isolate {
        let first_ever = standby_frames_after(&seen, 0).first().copied();
        isolate_checks(out, opts.journal, fault_t, fence_t, rarp, first_ever)?;
    }
    if let Some((p, heard)) = &promotion {
        // From the standby's first frame on: an ack just after the fault
        // can be a reply the primary released before the cut took effect.
        let since = first_standby.unwrap_or(rarp.expect("promoted"));
        let next = next_ack(out, since)?;
        let text = render_timing(
            &read_receiver_log(out)?,
            fault_t,
            heard.recv_t,
            fence_t,
            p.promoted,
            rarp.expect("promoted"),
            next,
        )?;
        write_new(&out.join("fence-timing"), &text)?;
        say(&format!("{scenario}: timing\n{text}"));
        if case == Case::Isolate {
            // What `bennu-rig eval-report` reads: the fault as the kill.
            write_new(
                &out.join("poc"),
                &format!(
                    "kill-t {fault_t}\n{}",
                    next.map_or(String::new(), |t| format!("client-next-ack-t {t}\n"))
                ),
            )?;
        }
        if let Some((candidate, workload)) = opts.eval {
            write_measure(
                out,
                trigger.t,
                candidate,
                workload,
                &sched.repl_netem.label(),
            )?;
        }
    }
    // The condition's cost is measured where the primary rides it out; a
    // failover case's numbers are its fence-timing.
    if let Some((_, c, false, _)) = &weather
        && c.expect == crate::weather::Expect::RideOut
    {
        weather_measure(out, fault_t)?;
    }
    if case.outcome() == Outcome::PrimaryServes {
        protection_report(out, scenario, fault_t)?;
    }
    if case == Case::Partition {
        witness_restart(&mut rig, out, &mut wit, witness_at, agent)?;
    }
    if opts.rejoin.is_some() {
        let old = crate::rejoin::OldPrimary {
            ram_dir: &primary_ram,
            ram_file: &primary_file,
            ram_size: knobs.machine.ram_bytes(),
        };
        let named = crate::rejoin::falsify(&mut rig, out, &old, &generation)?;
        if let Some(mode @ crate::rejoin::Mode::Rejoin { .. }) = opts.rejoin {
            let new = crate::rejoin::NewPrimary {
                ram_dir: &standby_ram,
                ram_file: &standby_file,
                knobs,
            };
            let journey = crate::rejoin::Journey {
                harness: &harness,
                sched: &sched,
            };
            crate::rejoin::rejoin(&mut rig, out, &old, &new, mode, &journey, named)?;
        }
    }
    Ok(())
}

/// A freeze journey: the standby detected for the right cause, within the
/// stated bound ([`Frozen::expected`]) plus [`FREEZE_SLACK`]. Writes
/// `freeze-timing` (fault -> detected, and the cause).
fn freeze_check(out: &Path, scenario: &str, what: Frozen, fault_t: u64) -> Result<()> {
    let (want, bound) = what.expected();
    let log = read_receiver_log(out)?;
    let det = log
        .lines()
        .find(|l| l.contains(" detected "))
        .ok_or("receiver.log: no detected line")?;
    let detected_t: u64 = det
        .split(' ')
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| format!("receiver.log: no stamp in '{det}'"))?;
    let cause = det.rsplit(' ').next().unwrap_or_default();
    let ms = detected_t.saturating_sub(fault_t) / 1_000_000;
    let text = format!(
        "frozen {}\ncause {cause}\nfault-to-detected-ms {ms}\nbound-ms {}\n",
        what.word(),
        bound.as_millis()
    );
    write_new(&out.join("freeze-timing"), &text)?;
    say(&format!("{scenario}: {}", text.replace('\n', "; ")));
    ensure(cause == want.word(), || {
        format!(
            "{} frozen: detected for cause '{cause}', want '{}': {det}",
            what.word(),
            want.word()
        )
    })?;
    ensure(
        detected_t >= fault_t && u128::from(ms) <= (bound + FREEZE_SLACK).as_millis(),
        || {
            format!(
                "{} frozen at {fault_t}: detected at {detected_t} ({ms} ms), bound {} ms + {} ms slack",
                what.word(),
                bound.as_millis(),
                FREEZE_SLACK.as_millis()
            )
        },
    )
}

/// `partition-qemu-dies` (TASK-0133, `want` `qemu-gone`) and
/// `partition-client-cut` (TASK-0183, `primary-uplink-down`): the standby
/// put the fault to the witness (its `suspected` line, before the fence)
/// for cause `want` within `bound` of the fault: the supervisor's notice,
/// not a silence, ended the wait. Writes `gone-timing`.
fn notice_check(
    out: &Path,
    scenario: &str,
    fault_t: u64,
    want: crate::detect::Cause,
    bound: Duration,
) -> Result<()> {
    let log = read_receiver_log(out)?;
    let line = log
        .lines()
        .find(|l| l.contains(" suspected "))
        .ok_or("receiver.log: no suspected line")?;
    let t: u64 = line
        .split(' ')
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| format!("receiver.log: no stamp in '{line}'"))?;
    let cause = line.rsplit(' ').next().unwrap_or_default();
    let ms = t.saturating_sub(fault_t) / 1_000_000;
    let text = format!(
        "cause {cause}\nfault-to-suspected-ms {ms}\nbound-ms {}\n",
        bound.as_millis()
    );
    write_new(&out.join("gone-timing"), &text)?;
    say(&format!("{scenario}: {}", text.replace('\n', "; ")));
    let want = want.word();
    ensure(cause == want, || {
        format!("notice: suspected for cause '{cause}', want '{want}': {line}")
    })?;
    ensure(t >= fault_t && u128::from(ms) <= bound.as_millis(), || {
        format!(
            "fault at {fault_t}: suspected at {t} ({ms} ms), bound {} ms",
            bound.as_millis()
        )
    })
}

/// TASK-0132: the primary's supervisor stepped down on its uplink after
/// the fault (planted: with the uplink up), and the standby's claims
/// carried its own uplink's carrier: up and granted (`partition-client-cut`),
/// or down, each refused `uplink-down` and never granted
/// (`-standby-down`; no promotion, which the checker judges too).
fn uplink_check(out: &Path, scenario: &str, case: Case, fault_t: u64) -> Result<()> {
    let stamp = |l: &str| l.split(' ').nth(2).and_then(|t| t.parse::<u64>().ok());
    let err = read(out, "supervisor.stderr")?;
    let down = err
        .lines()
        .filter(|l| l.contains(" uplink ") && l.contains(" stepping down"))
        .find(|l| stamp(l).is_some_and(|t| t >= fault_t))
        .ok_or("supervisor.stderr: no step-down on the uplink after the fault")?;
    let planted = down.ends_with(" planted-false-uplink-down");
    ensure(planted == (case == Case::StandbyUplinkDown), || {
        format!("step-down planted {planted} in {case:?}: {down}")
    })?;
    let wlog = read(out, "witness.log")?;
    let claims: Vec<&str> = wlog
        .lines()
        .filter(|l| l.contains(&format!(" claim {FIRST_TERM} {STANDBY} ")))
        .collect();
    let log = read_receiver_log(out)?;
    let granted = log.lines().any(|l| l.contains(" granted "));
    let refused = log
        .lines()
        .filter(|l| {
            l.contains(&format!(
                " claim-refused {FIRST_TERM} uplink-down {STANDBY}"
            ))
        })
        .count();
    let ok = match case {
        Case::ClientCut => {
            granted && !claims.is_empty() && claims.iter().all(|c| c.contains(" uplink up "))
        }
        _ => {
            !granted
                && refused > 0
                && claims.iter().all(|c| c.contains(" uplink down "))
                && read(out, "rig.log")?
                    .lines()
                    .all(|l| !l.contains(&format!(" fence {PRIMARY}")))
        }
    };
    ensure(ok, || {
        format!(
            "{case:?}: granted {granted}, {refused} claim(s) refused uplink-down, witness saw {claims:?}"
        )
    })?;
    say(&format!(
        "{scenario}: supervisor '{}'; {} claim(s) at the witness, granted {granted}, {refused} refused uplink-down",
        down.trim(),
        claims.len()
    ));
    Ok(())
}

/// [`Opts::blip_first`]: between the outage (at `blip_t`) and the fault
/// the witness refused at least one claim (it heard the primary), committed
/// a batch after its last refusal (it went on applying), and then
/// promoted that batch or a newer one, by `receiver.log`.
fn refused_then_promoted(out: &Path, scenario: &str, blip_t: u64, fault_t: u64) -> Result<()> {
    let log = read_receiver_log(out)?;
    let stamped = |l: &str| l.split(' ').next().and_then(|t| t.parse::<u64>().ok());
    let word = |l: &str, i: usize| l.split(' ').nth(i).map(str::to_string);
    let refused: Vec<u64> = log
        .lines()
        .filter(|l| word(l, 1).as_deref() == Some("claim-refused") && l.contains(" holder-heard "))
        .filter_map(stamped)
        .filter(|&t| t >= blip_t && t < fault_t)
        .collect();
    let last_refusal = *refused.last().ok_or_else(|| {
        format!(
            "no claim refused by a witness that heard the primary between the outage at {blip_t} \
             and the fault"
        )
    })?;
    let committed_after = log
        .lines()
        .filter(|l| word(l, 1).as_deref() == Some("committed"))
        .filter(|l| stamped(l).is_some_and(|t| t > last_refusal && t < fault_t))
        .filter_map(|l| word(l, 2)?.parse::<u64>().ok())
        .max()
        .ok_or_else(|| format!("no batch committed after the refusal at {last_refusal}"))?;
    let promoted = log
        .lines()
        .find(|l| word(l, 1).as_deref() == Some("self-promoted"))
        .and_then(|l| word(l, 2)?.parse::<u64>().ok())
        .ok_or("receiver.log: no self-promoted line")?;
    say(&format!(
        "{scenario}: {} claim(s) refused after the outage; batch {committed_after} committed after \
         the last; promoted {promoted}",
        refused.len()
    ));
    ensure(promoted >= committed_after, || {
        format!(
            "promoted {promoted}, older than batch {committed_after} committed after the refusal"
        )
    })
}

/// The manifest, with the case's outcome ([`Case::outcome`]) declared
/// before the run.
fn fence_manifest(
    out: &Path,
    harness: &Path,
    sched: &crate::schedule::Schedule,
    case: Case,
    protected: bool,
) -> Result<Manifest> {
    let expect = Some(match case.outcome() {
        Outcome::Promoted => Expect {
            promoted: Some(STANDBY.into()),
            emitters: vec![STANDBY.into()],
            serving: Some(STANDBY.into()),
            protected: Some(protected),
        },
        Outcome::PrimaryServes => Expect {
            promoted: None,
            emitters: vec![PRIMARY.into()],
            serving: Some(PRIMARY.into()),
            protected: Some(protected),
        },
        Outcome::Outage => Expect {
            promoted: None,
            emitters: vec![],
            serving: None,
            protected: Some(protected),
        },
    });
    let m = Manifest {
        nonce: fresh_nonce(harness)?,
        min_acks_before_kill: sched.kill_after_ack,
        primary: PRIMARY.into(),
        standbys: vec![STANDBY.into()],
        links: topo::links_of(PRIMARY)
            .into_iter()
            .map(|l| (l, PRIMARY.to_string()))
            .collect(),
        crash_point: None,
        expect,
    };
    write_new(&out.join("manifest"), &m.render())?;
    Ok(m)
}

/// Start the witness in its namespace, its lease in `<out>/witness-state`
/// (a tmpfs of the rig: it survives the witness process, not a host power
/// loss; on this host a ZFS fsync pair cost about 200 ms of takeover), its
/// log `witness.log`. `suffix` names the stderr file of a restart. Returns
/// once it listens.
pub(crate) fn start_witness(
    rig: &mut Rig,
    out: &Path,
    at: SocketAddr,
    agent: SocketAddr,
    plant: Option<&str>,
    suffix: &str,
) -> Result<(Child, String)> {
    let exe = rig.exe().to_string_lossy().into_owned();
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let (listen, state, log, agent) = (
        at.to_string(),
        s(&out.join("witness-state/lease")),
        s(&out.join("witness.log")),
        agent.to_string(),
    );
    let holder_timeout = DETECT_TIMEOUT_MS.to_string();
    let mut argv = vec![
        exe.as_str(),
        "witness",
        "--listen",
        &listen,
        "--state",
        &state,
        "--log",
        &log,
        "--fence-agent",
        &agent,
        "--init-holder",
        PRIMARY,
        "--holder-timeout-ms",
        &holder_timeout,
    ];
    if let Some(p) = plant {
        argv.extend(["--plant", p]);
    }
    let stderr = out.join(format!("witness{suffix}.stderr"));
    let mut c = rig.spawn_logged(WITNESS, &argv, &stderr)?;
    let mut first = String::new();
    BufReader::new(c.stdout.as_mut().expect("piped"))
        .read_line(&mut first)
        .map_err(|e| format!("witness: {e}"))?;
    if !first.starts_with("listening") {
        let _ = c.kill();
        let _ = c.wait();
        return Err(format!(
            "witness did not start: '{}' {}",
            first.trim_end(),
            fs::read_to_string(&stderr).unwrap_or_default()
        ));
    }
    Ok((c, first.trim_end().to_string()))
}

/// The witness and fence agent every detector needs (TASK-0092: the
/// standby promotes only on a grant): starts both, the primary holding
/// term [`FIRST_TERM`]. Returns the witness and the receiver's arguments
/// that name it.
/// The witness's address: claims over TCP, heartbeats over UDP; its
/// tunnel address once the rig brought the tunnel up ([`crate::tunnel`]).
pub(crate) fn witness_addr() -> SocketAddr {
    let ip = if crate::tunnel::enabled() {
        crate::tunnel::addr(WITNESS)
    } else {
        topo::addr(WITNESS, topo::Segment::Wit).expect("the witness has an address")
    };
    SocketAddr::from((ip, WITNESS_PORT))
}

pub(crate) fn start_witness_for_detector(
    rig: &mut Rig,
    out: &Path,
) -> Result<(Child, Vec<String>)> {
    let agent = rig.start_fence_agent(false)?;
    let at = witness_addr();
    rig.mount_tmpfs("witness-state")?;
    let (child, _) = start_witness(rig, out, at, agent, None, "")?;
    let args = [
        "--witness",
        &at.to_string(),
        "--term",
        &FIRST_TERM.to_string(),
        "--node",
        STANDBY,
        "--uplink",
        topo::Segment::Up.name(),
    ]
    .map(String::from)
    .to_vec();
    Ok((child, args))
}

/// What a partition cuts: the primary's replication and witness links,
/// in one batch. Its client link stays up, so it could serve; the
/// witness hears it no more and grants the standby (PRD decision 15). A
/// replication link cut alone is ridden out: the witness still hears the
/// primary.
fn partition_links() -> Vec<String> {
    vec!["primary-repl".into(), "primary-wit".into()]
}

/// The delayed-ack plant, from the client's hold after ack K: hold what
/// the replication link carries toward the primary (the run releases it),
/// keep the stream quiet [`ACK_DELAY_QUIET`], release the client for its
/// last transaction, wait until the standby committed the batch holding
/// the reply (its ack is then held), and cut the replication link as the
/// fault on ack K. Returns that epoch, when it was seen committed, and
/// the fault's stamp.
fn delay_then_partition(
    rig: &mut Rig,
    out: &Path,
    release: &Path,
    k: u64,
) -> Result<(u64, Instant, u64)> {
    rig.hold_toward_node("primary-repl")?;
    let before = committed(&read_receiver_log(out)?).last().copied();
    thread::sleep(ACK_DELAY_QUIET);
    write_new(release, "released\n")?;
    let deadline = Instant::now() + SUPERVISOR_TIMEOUT;
    let e = loop {
        if let Some(&e) = committed(&read_receiver_log(out)?)
            .iter()
            .find(|&&e| Some(e) > before)
        {
            break e;
        }
        if Instant::now() > deadline {
            return Err(format!(
                "no batch committed after the client's release within {SUPERVISOR_TIMEOUT:?}"
            ));
        }
        thread::sleep(POLL);
    };
    rig.event(|t| RigEvent::Note {
        t,
        text: format!("standby committed epoch {e}; its ack is held"),
    })?;
    let committed_at = Instant::now();
    Ok((e, committed_at, rig.cut_all_on_ack(&partition_links(), k)?))
}

/// Epochs of the `committed` lines of a receiver log, in order. Pure.
fn committed(log: &str) -> Vec<u64> {
    log.lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            (w.nth(1) == Some("committed")).then(|| w.next()?.parse().ok())?
        })
        .collect()
}

/// TASK-0157: the primary saw the stream error (`standby-lost`) and its
/// very next line is the grant (`unprotected term 2`): sole at once on the
/// error, not a bound later.
fn lost_then_sole(out: &Path) -> Result<()> {
    let log = read(out, "supervisor.log")?;
    let mut lines = log.lines().skip_while(|l| !l.contains(" standby-lost "));
    let lost = lines.next().ok_or("no standby-lost in supervisor.log")?;
    let next = lines.next().unwrap_or("");
    ensure(
        next.contains(&format!(" unprotected term {} ", FIRST_TERM + 1)),
        || format!("after '{lost}' the supervisor logged '{next}', not the sole grant"),
    )?;
    say(&format!(
        "the stream error, then the grant: '{lost}', '{next}'"
    ));
    Ok(())
}

/// TASK-0158: the old primary got the delayed ack of epoch `e`, read the
/// lease (the standby's term) and ended lost-lease without releasing `e`.
fn lease_lost_check(out: &Path, e: u64, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    let want = format!(" lease-lost epoch {e} ");
    while !read(out, "supervisor.log")?.contains(&want) {
        ensure(Instant::now() < deadline, || {
            format!("no '{}' in supervisor.log within {timeout:?}", want.trim())
        })?;
        thread::sleep(POLL);
    }
    ensure(!epoch_records(out)?.iter().any(|r| r.epoch == e), || {
        format!("epoch {e} released although the lease was lost")
    })?;
    say(&format!(
        "the old primary read the lease on the late ack of epoch {e}: lost, nothing released"
    ));
    Ok(())
}

/// Wait until the supervisor logged epoch `e` (it logs an epoch once it
/// released it); its (released, acked) stamps.
fn wait_release(out: &Path, e: u64, timeout: Duration) -> Result<(u64, u64)> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(r) = epoch_records(out)?.into_iter().find(|r| r.epoch == e) {
            return released(&r);
        }
        if Instant::now() > deadline {
            return Err(format!(
                "the primary did not release epoch {e} within {timeout:?}: the delayed ack never \
                 arrived"
            ));
        }
        thread::sleep(POLL);
    }
}

fn released(r: &EpochRecord) -> Result<(u64, u64)> {
    let acked = r
        .acked_t
        .ok_or_else(|| format!("epoch {} released without an ack", r.epoch))?;
    Ok((r.released_t, acked))
}

/// Stamps of the guest frames the standby's links carried at or after
/// `t`, in order. Pure.
fn standby_frames_after(seen: &[Seen], t: u64) -> Vec<u64> {
    let mut v: Vec<u64> = seen
        .iter()
        .filter(|s| s.node == STANDBY && s.t >= t && s.headers.src_mac == GUEST_MAC)
        .map(|s| s.t)
        .collect();
    v.sort_unstable();
    v
}

/// The isolated primary's journeys: the rig promoted nothing; the fence
/// precedes the standby's RARP. PoC-J: judged from outside, the standby's
/// first guest frame of the whole run follows the fence; by its own log,
/// it re-emitted and then injected after the grant. The planted early
/// re-emission fired before the fault and the verdict names the second
/// emitter.
fn isolate_checks(
    out: &Path,
    journal: Journal,
    fault_t: u64,
    fence_t: Option<u64>,
    rarp: Option<u64>,
    first_standby: Option<u64>,
) -> Result<()> {
    rig_did_not_promote(out)?;
    let f = fence_t.ok_or("no 'fence primary' in rig.log")?;
    let r = rarp.ok_or("no RARP of the standby")?;
    ensure(f < r, || {
        format!("fence at {f}, RARP at {r}: not fenced first")
    })?;
    let log = read_receiver_log(out)?;
    let stamp = |word: &str| {
        log.lines().find_map(|l| {
            let mut w = l.split(' ');
            let t: u64 = w.next()?.parse().ok()?;
            (w.next() == Some(word)).then_some(t)
        })
    };
    match journal {
        Journal::Off => Ok(()),
        Journal::On => {
            let s = first_standby.ok_or("the standby emitted nothing")?;
            let (g, re, inj) = (stamp("granted"), stamp("re-emitted"), stamp("injected"));
            ensure(
                f < s && fault_t < s && g.is_some() && g < re && re.is_some() && re <= inj,
                || {
                    format!(
                        "PoC-J out of order: fault {fault_t}, fence {f}, standby's first frame \
                         {s}; receiver: granted {g:?}, re-emitted {re:?}, injected {inj:?}"
                    )
                },
            )?;
            say(&format!(
                "PoC-J: fence at {f}, the standby's first frame {} ms after it; re-emitted {} ms \
                 and injected {} ms after the grant",
                (s - f) / 1_000_000,
                re.zip(g).map_or(0, |(a, b)| a - b) / 1_000_000,
                inj.zip(g).map_or(0, |(a, b)| a - b) / 1_000_000
            ));
            Ok(())
        }
        Journal::EarlyReemit => {
            let p = stamp("planted-early-reemit").ok_or("plant void: no planted-early-reemit")?;
            let verdict = read(out, "verdict")?;
            ensure(
                p < fault_t
                    && verdict
                        .lines()
                        .any(|l| l.starts_with("reason two-emitters primary standby ")),
                || {
                    format!(
                        "planted re-emission at {p} (fault {fault_t}) not reported as a second \
                         emitter:\n{verdict}"
                    )
                },
            )?;
            say(&format!(
                "PoC-J plant: re-emitted before the fault ({} ms), the verdict names two emitters",
                (fault_t - p) / 1_000_000
            ));
            Ok(())
        }
    }
}

/// `measure` for `bennu-rig eval-report`: the client's acks up to the
/// fault's trigger ack (`window_end`).
/// Apply a weather schedule from now: the first step carries the trigger
/// (the run's fault), each later one waits for its offset. Returns the
/// first step's stamp. `release`: the held client's release file, written
/// once the first step is stamped.
fn apply_weather(
    rig: &mut Rig,
    steps: &[crate::weather::Step],
    k: u64,
    release: Option<&Path>,
) -> Result<u64> {
    let start = Instant::now();
    let mut first = None;
    for st in steps {
        let due = Duration::from_millis(st.at_ms);
        thread::sleep(due.saturating_sub(start.elapsed()));
        let t = rig.weather(crate::weather::LINK, st, first.is_none().then_some(k))?;
        if let (None, Some(r)) = (first, release) {
            write_new(r, "released\n")?;
        }
        first.get_or_insert(t);
    }
    first.ok_or_else(|| "weather: an empty schedule".into())
}

/// `measure` of a weather ride-out run, read by `bennu-rig
/// weather-report` through [`crate::poc_report::policy_run`]: the window
/// is the condition, from the fault to the client's last ack.
fn weather_measure(out: &Path, fault_t: u64) -> Result<()> {
    let acks = crate::trigger::scan(&read(out, "client.log")?).acks;
    let end = acks.last().map_or(fault_t, |a| a.t);
    let n = acks.iter().filter(|a| a.t > fault_t).count();
    write_new(
        &out.join("measure"),
        &format!(
            "bennu-measure 1\npolicy {}\nworkload txn\ngate queue\nwindow-start-t {fault_t}\n\
             window-end-t {end}\nacks {n}\n",
            crate::policy::DEFAULT
        ),
    )
}

fn write_measure(
    out: &Path,
    window_end: u64,
    candidate: &str,
    workload: &str,
    link: &str,
) -> Result<()> {
    let acks = crate::trigger::scan(&read(out, "client.log")?).acks;
    let start = acks.first().map_or(window_end, |a| a.t);
    let n = acks.iter().filter(|a| a.t <= window_end).count();
    write_new(
        &out.join("measure"),
        &format!(
            "bennu-measure 1\npolicy {}\nworkload {workload}\ngate queue\nwindow-start-t {start}\n\
             window-end-t {window_end}\nacks {n}\ncandidate {candidate}\nlink {link}\n",
            crate::policy::DEFAULT
        ),
    )
}

/// Guest frames the primary's links carried (captured in front of the
/// cut, delivered or not) at or after `t`. Pure.
fn primary_frames_after(seen: &[Seen], t: u64) -> usize {
    seen.iter()
        .filter(|s| s.node == PRIMARY && s.t >= t && s.headers.src_mac == GUEST_MAC)
        .count()
}

/// How long after the client ended a stale standby may still be running:
/// it claims within the detection timeout plus the probe after the kill,
/// well inside the client's outage timeout.
const STALE_EXIT_BOUND: Duration = Duration::from_secs(2);

/// [`Case::StaleKilled`], before ack K: once the primary went sole
/// (`unprotected` on its stdout), restart the witness; it must restore
/// the sole lease (term 2, the primary), so the stale standby's claim
/// after the kill meets the restarted witness (TASK-0136 AC 6).
fn stale_setup(
    rig: &mut Rig,
    out: &Path,
    sup: &mut crate::poc::Supervisor,
    wit: &mut (Child, String),
    at: SocketAddr,
    agent: SocketAddr,
) -> Result<()> {
    let u = sup.wait_line("unprotected", SUPERVISOR_TIMEOUT)?;
    wit.0
        .kill()
        .and_then(|()| wit.0.wait().map(drop))
        .map_err(|e| format!("kill witness: {e}"))?;
    *wit = start_witness(rig, out, at, agent, None, "-restart")?;
    let want = format!("term {} holder {PRIMARY} restored", FIRST_TERM + 1);
    ensure(wit.1.ends_with(&want), || {
        format!(
            "the restarted witness lost the sole lease: '{}', want '{want}'",
            wit.1
        )
    })?;
    say(&format!(
        "primary went sole ({u}); witness restarted: {}",
        wit.1
    ));
    Ok(())
}

/// Wait up to `bound` for the standby node's receiver to end
/// resync-needed (its agent then starts a fresh standby); the node log's
/// line saying so.
pub(crate) fn wait_resync(out: &Path, bound: Duration) -> Result<String> {
    let deadline = Instant::now() + bound;
    loop {
        if let Some(l) = crate::nodes::log(out, STANDBY)?
            .lines()
            .find(|l| l.contains(" receiver exited ") && l.ends_with(crate::receiver::RESYNC))
        {
            return Ok(l.split_once(' ').map_or(l, |(_, r)| r).to_string());
        }
        if Instant::now() > deadline {
            return Err(format!(
                "the standby's receiver did not end {} within {} ms",
                crate::receiver::RESYNC,
                bound.as_millis()
            ));
        }
        thread::sleep(POLL);
    }
}

/// The stamp of the first line of `log` whose second word is `word` and
/// that contains `with`.
fn stamp_of(log: &str, word: &str, with: &str) -> Option<u64> {
    log.lines().find_map(|l| {
        let mut w = l.split(' ');
        let t = w.next()?.parse().ok()?;
        (w.next() == Some(word) && l.contains(with)).then_some(t)
    })
}

/// The standby lost: the primary held its output until the witness named
/// it sole holder, then served on. Checked in this order (the planted
/// early release fails the first): no guest frame of the primary after
/// the fault plus [`OUTAGE_GRACE`] and before the witness's `sole` note;
/// the witness's lease is term 2, the primary; the supervisor logged
/// `unprotected term 2`; the client was served to the end.
/// Bounds the primary's status saying unprotected after its standby was
/// lost (TASK-0142 AC 1).
const STATUS_UNPROTECTED_BOUND: Duration = Duration::from_secs(2);

/// `bennu-rig status --file status-primary`: whether it exited 0, and
/// what it printed.
fn status_cmd(rig: &Rig, out: &Path) -> Result<(bool, String)> {
    let file = out.join(format!("status-{PRIMARY}"));
    let o = std::process::Command::new(rig.exe())
        .args(["status", "--file"])
        .arg(&file)
        .output()
        .map_err(|e| format!("{} status: {e}", rig.exe().display()))?;
    Ok((
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    ))
}

/// TASK-0142: the primary's status said protected (exit 0) before the
/// standby was lost, says unprotected within [`STATUS_UNPROTECTED_BOUND`]
/// of the fault (exit 1), and its newest acked epoch is the newest acked
/// epoch of `supervisor.log`, which poc-report reads. Writes `status-check`.
fn status_check(
    rig: &Rig,
    out: &Path,
    scenario: &str,
    before: (bool, String),
    fault_t: u64,
) -> Result<()> {
    ensure(before.0 && before.1.contains("\nphase protected\n"), || {
        format!(
            "status before the fault: exit 0 and protected wanted:\n{}",
            before.1
        )
    })?;
    let file = out.join(format!("status-{PRIMARY}"));
    let deadline = Instant::now() + STATUS_UNPROTECTED_BOUND;
    let seen_t = loop {
        let text = fs::read_to_string(&file).unwrap_or_default();
        if crate::status::phase(&text).as_deref() == Some("unprotected") {
            break bennu_harness::text::now_ns();
        }
        ensure(Instant::now() < deadline, || {
            format!(
                "status not unprotected within {STATUS_UNPROTECTED_BOUND:?} of the fault:\n{text}"
            )
        })?;
        thread::sleep(Duration::from_millis(5));
    };
    let after = status_cmd(rig, out)?;
    ensure(
        !after.0 && after.1.contains("\nphase unprotected\n"),
        || {
            format!(
                "status after the fault: exit 1 and unprotected wanted:\n{}",
                after.1
            )
        },
    )?;
    let logged = epoch_records(out)?
        .iter()
        .filter(|r| r.acked_t.is_some())
        .map(|r| r.epoch)
        .max();
    let shown = crate::status::acked(&after.1);
    ensure(shown.is_some() && shown == logged, || {
        format!("status acked {shown:?}, supervisor.log's newest acked epoch {logged:?}")
    })?;
    let ms = seen_t.saturating_sub(fault_t) as f64 / 1e6;
    let text = format!(
        "before exit 0\n{}fault -> unprotected-ms {ms:.1}\nafter exit 1\n{}acked {} = supervisor.log\n",
        before.1,
        after.1,
        shown.unwrap_or(0)
    );
    write_new(&out.join("status-check"), &text)?;
    say(&format!(
        "{scenario}: status protected before, unprotected {ms:.1} ms after the fault, acked {} as logged",
        shown.unwrap_or(0)
    ));
    Ok(())
}

fn sole_check(out: &Path, seen: &[Seen], fault_t: u64) -> Result<()> {
    let grace = u64::try_from(OUTAGE_GRACE.as_nanos()).map_err(|e| e.to_string())?;
    let wlog = read(out, "witness.log")?;
    let sole_t = stamp_of(&wlog, "sole", PRIMARY).unwrap_or(u64::MAX);
    let early = seen
        .iter()
        .filter(|s| s.node == PRIMARY && s.headers.src_mac == GUEST_MAC)
        .filter(|s| s.t >= fault_t + grace && s.t < sole_t)
        .count();
    ensure(early == 0, || {
        format!(
            "{early} guest frame(s) of {PRIMARY} after the fault and before the witness's sole grant: output before the grant"
        )
    })?;
    let lease = read(out, "witness-state/lease").and_then(|t| witness::read_state(t.as_bytes()))?;
    let want = FIRST_TERM + 1;
    let sup_log = read(out, "supervisor.log")?;
    let end = crate::trigger::scan(&read(out, "client.log")?).end;
    ensure(
        lease.term == want
            && lease.holder == PRIMARY
            && sup_log.contains(&format!(" unprotected term {want} "))
            && end.as_deref() == Some("done"),
        || format!("not one sole term change: lease {lease:?}, client end {end:?}"),
    )?;
    say(&format!(
        "sole: the primary held until the witness's grant {} ms after the fault, then served on \
         (lease term {want} holder {PRIMARY})",
        sole_t.saturating_sub(fault_t) / 1_000_000
    ));
    Ok(())
}

/// [`Case::StaleKilled`] after the kill. Honest: the standby's claim
/// carrying term 1 was refused stale-term, it ended non-zero (`exit`)
/// without promoting or emitting. Planted (`adopt`): it took the lease's
/// term and promoted (the checker's outcome-mismatch is the verdict).
/// Writes `stale-timing` (fault -> refusal).
fn stale_check(
    out: &Path,
    seen: &[Seen],
    fault_t: u64,
    exit: Option<String>,
    adopt: bool,
) -> Result<()> {
    // The stale standby's own log: its node starts a fresh standby after it.
    let log = read(out, "receiver.log")?;
    let refused = stamp_of(&log, "claim-refused", &format!("{FIRST_TERM} stale-term "));
    let promoted = log.lines().any(|l| l.contains(" self-promoted "));
    if adopt {
        ensure(promoted && log.contains(" planted-adopt-term "), || {
            "plant void: the standby did not adopt the term and promote".into()
        })?;
        let client =
            bennu_harness::client_log::ClientLog::parse(&read(out, "client.log")?, "client.log")
                .map_err(|e| e.to_string())?;
        let q = bennu_harness::query::QueryResult::parse(&read(out, "stale-query")?, "stale-query")
            .map_err(|e| e.to_string())?;
        let records = match &q.outcome {
            bennu_harness::query::QueryOutcome::Records(r) => r.clone(),
            other => return Err(format!("stale-query: {other:?}")),
        };
        let missing: Vec<String> = bennu_harness::ids::compare(&client, &records)
            .into_iter()
            .filter(|d| matches!(d, bennu_harness::ids::Difference::Missing(_)))
            .map(|d| d.line())
            .collect();
        write_new(
            &out.join("stale-missing"),
            &format!("{}\n", missing.join("\n")),
        )?;
        ensure(!missing.is_empty(), || {
            "plant void: the promoted stale standby holds every acknowledged ID".into()
        })?;
        say(&format!(
            "planted: the stale standby adopted the lease's term and promoted its old generation; \
             {} acknowledged ID(s) missing on it, first: {}",
            missing.len(),
            missing[0]
        ));
        return Ok(());
    }
    let from_standby = standby_frames_after(seen, fault_t).len();
    let ok = exit
        .as_deref()
        .is_some_and(|e| e.contains(&format!("exit status: {}", crate::receiver::RESYNC_EXIT)));
    let ms = refused.map(|t| t.saturating_sub(fault_t) / 1_000_000);
    write_new(
        &out.join("stale-timing"),
        &format!(
            "fault-to-refused-ms {}\nreceiver-exit {}\n",
            ms.map_or("none".into(), |m| m.to_string()),
            exit.clone().unwrap_or_else(|| "running".into())
        ),
    )?;
    ensure(
        refused.is_some() && ok && !promoted && from_standby == 0,
        || {
            format!(
                "stale standby: refused stale-term at {refused:?}, exit {exit:?}, self-promoted \
             {promoted}, {from_standby} guest frame(s) from {STANDBY}"
            )
        },
    )?;
    say(&format!(
        "stale standby refused stale-term {} ms after the kill and ended ({}); never promoted",
        ms.unwrap_or(0),
        exit.clone().unwrap_or_else(|| "?".into())
    ));
    Ok(())
}

/// The primary without acks releases nothing: no guest frame of the
/// primary after the standby's kill plus [`OUTAGE_GRACE`] (an ack sent
/// just before the kill may still release its epoch), and the client
/// timed out.
fn outage_check(out: &Path, seen: &[Seen], kill_t: u64) -> Result<()> {
    let grace = u64::try_from(OUTAGE_GRACE.as_nanos()).map_err(|e| e.to_string())?;
    let late = primary_frames_after(seen, kill_t + grace);
    let end = crate::trigger::scan(&read(out, "client.log")?).end;
    ensure(late == 0 && end.as_deref() == Some("timeout"), || {
        format!(
            "after the fault the primary emitted {late} guest frame(s) (beyond {} ms), \
             client end {end:?}: output without an ack",
            OUTAGE_GRACE.as_millis()
        )
    })?;
    say(&format!(
        "outage, as wanted: no guest frame from {PRIMARY} after the fault, client timed out"
    ));
    Ok(())
}

/// The client's first ack after `t`.
fn next_ack(out: &Path, t: u64) -> Result<Option<u64>> {
    Ok(crate::trigger::scan(&read(out, "client.log")?)
        .acks
        .iter()
        .find(|a| a.t > t)
        .map(|a| a.t))
}

/// The `fence-timing` artifact: each step from the fault, ms. The
/// `granted` stamp is the standby's (receiver.log). Pure.
fn render_timing(
    receiver_log: &str,
    fault_t: u64,
    last_heartbeat: u64,
    fence_t: Option<u64>,
    cont_t: u64,
    rarp_t: u64,
    next_ack: Option<u64>,
) -> Result<String> {
    let stamp_of = |word: &str| {
        receiver_log.lines().find_map(|l| {
            let mut w = l.split(' ');
            let t: u64 = w.next()?.parse().ok()?;
            (w.next() == Some(word)).then_some(t)
        })
    };
    let detected = stamp_of("detected").ok_or("receiver.log: no detected line")?;
    let granted = stamp_of("granted").ok_or("receiver.log: no granted line")?;
    // PoC-J only; "none" otherwise.
    let (reemitted, injected) = (stamp_of("re-emitted"), stamp_of("injected"));
    let ms = |t: Option<u64>| {
        t.map_or("none".to_string(), |t| {
            format!("{:.1}", (t as i128 - fault_t as i128) as f64 / 1e6)
        })
    };
    Ok(format!(
        "fault-to-last-heartbeat-ms {}\nfault-to-detected-ms {}\nfault-to-fenced-ms {}\n\
         fault-to-granted-ms {}\nfault-to-cont-ms {}\nfault-to-promoted-rarp-ms {}\n\
         fault-to-reemitted-ms {}\nfault-to-injected-ms {}\nfault-to-next-reply-ms {}\n",
        ms(Some(last_heartbeat)),
        ms(Some(detected)),
        ms(fence_t),
        ms(Some(granted)),
        ms(Some(cont_t)),
        ms(Some(rarp_t)),
        ms(reemitted),
        ms(injected),
        ms(next_ack),
    ))
}

/// AC: the witness restarts after granting term 2 and refuses a second
/// term 2. SIGKILL it, start it again on the same state, then claim term
/// 2 carrying term 1 for the old primary (refused) and for the standby
/// (the same grant again). Writes `witness-restart`.
fn witness_restart(
    rig: &mut Rig,
    out: &Path,
    wit: &mut (Child, String),
    at: SocketAddr,
    agent: SocketAddr,
) -> Result<()> {
    wit.0
        .kill()
        .and_then(|()| wit.0.wait().map(drop))
        .map_err(|e| format!("kill witness: {e}"))?;
    let restarted = start_witness(rig, out, at, agent, None, "-restart")?;
    let exe = rig.exe().to_string_lossy().into_owned();
    let at_s = at.to_string();
    let term = FIRST_TERM.to_string();
    // From the standby's namespace: the fenced primary cannot reach the
    // witness at all, which is the point of the fence.
    let mut claim = |node: &str| {
        rig.run(
            STANDBY,
            &[
                &exe,
                "claim",
                "--witness",
                &at_s,
                "--term",
                &term,
                "--node",
                node,
            ],
        )
    };
    let old = claim(PRIMARY)?;
    let same = claim(STANDBY)?;
    let text = format!(
        "restarted {}\nclaim {FIRST_TERM} {PRIMARY}: {}\nclaim {FIRST_TERM} {STANDBY}: {}\n",
        restarted.1,
        old.trim_end(),
        same.trim_end()
    );
    write_new(&out.join("witness-restart"), &text)?;
    *wit = restarted;
    let want_term = FIRST_TERM + 1;
    ensure(
        wit.1
            .ends_with(&format!("term {want_term} holder {STANDBY} restored"))
            && old.starts_with("refused stale-term")
            && same.trim_end() == format!("granted {want_term}"),
        || format!("the restarted witness forgot or regranted its lease:\n{text}"),
    )?;
    say(&format!(
        "witness restart: lease term {want_term} holder {STANDBY} restored; a second term \
         {want_term} for {PRIMARY} refused\n{text}"
    ));
    Ok(())
}

/// `bennu-rig claim`: one claim, its reply on stdout.
pub fn claim_cli(at: SocketAddr, term: u64, node: &str, uplink: Option<bool>) -> Result<()> {
    let r = witness::request(
        at,
        &witness::claim_line(term, node, uplink),
        witness::FENCE_TIMEOUT * 2,
    )?;
    print!("{r}");
    Ok(())
}

/// A fence journey's processes once both nodes are up.
struct Started {
    boot: Duration,
    install_t: u64,
    emitter: Emitter,
    resident_t: u64,
    /// The standby's node agent (legacy: its receiver).
    recv: Supervisor,
    /// The primary's node agent (legacy: its supervisor).
    sup: Supervisor,
    /// The supervisor's `ready` line.
    first: String,
}

/// What a case adds to the node agents' own options: plants, PoC-J, the
/// shipping-path settings it varies.
struct NodeOpts {
    supervise: Vec<String>,
    receive: Vec<String>,
    /// Config lines (`unprotected-after never`).
    extra: Vec<String>,
}

impl NodeOpts {
    fn of(case: Case, opts: &Opts, weather: Option<crate::weather::Plant>) -> NodeOpts {
        let mut n = NodeOpts {
            supervise: Vec::new(),
            receive: Vec::new(),
            extra: Vec::new(),
        };
        let mut sup = |a: &str, v: String| n.supervise.extend([a.to_string(), v]);
        if opts.journal != Journal::Off {
            sup("--frames", "yes".into());
        }
        let plant = if case == (Case::StandbyKilled { unprotected: true }) {
            Some("early-release")
        } else if opts.reprotect.is_some_and(|r| r.stale_hello) {
            Some("stale-hello")
        } else if opts.reprotect.is_some_and(|r| r.same_epoch) {
            Some("same-epoch-switch")
        } else if matches!(case, Case::SelfCheck { .. }) {
            Some("blind-trigger")
        } else if case == (Case::ReceiverKilled { exit: true }) {
            Some("exit-on-stream-error")
        } else if case == Case::FalseQemuGone {
            Some("false-qemu-gone")
        } else if case == Case::StandbyUplinkDown {
            Some("false-uplink-down")
        } else if case == (Case::OldPrimaryReturns { open: true }) {
            Some("open-without-grant")
        } else if matches!(
            case,
            Case::ReturnsLateAck { any: true } | Case::DelayedAck { .. }
        ) {
            // fence-delayed-ack judges the fence alone: without the lease
            // check (TASK-0158) the late ack releases, and the fence must
            // drop it (or, planted away, two emitters).
            Some("release-on-any-ack")
        } else if weather == Some(crate::weather::Plant::ReleaseOnSend) {
            Some("release-on-send")
        } else {
            None
        };
        if let Some(p) = plant {
            sup("--plant", p.into());
        }
        if matches!(case, Case::SelfCheck { .. }) {
            // Output only: a background cut would release what the blinded
            // trigger holds before the watchdog's bound.
            sup("--policy", "output".into());
        }
        if matches!(case, Case::DelayedAck { .. } | Case::ReturnsLateAck { .. }) {
            // The delayed ack needs the one cut the reply triggers, and no
            // background cut whose ack would be the one delayed instead.
            sup("--policy", "output".into());
        }
        if let Some(p) = opts.pages {
            sup("--pages", p.into());
        }
        if let Some(k) = opts.inflight {
            sup("--inflight", k.to_string());
        }
        if let Some(s) = opts.live_seed {
            sup("--live-seed", s.to_string());
        }
        let mut recv = |a: &str, v: String| n.receive.extend([a.to_string(), v]);
        if opts.journal != Journal::Off {
            recv("--journal", "yes".into());
            if let Some(k) = opts.inflight.filter(|&k| k > 1) {
                recv("--inflight", k.to_string());
            }
        }
        let plant = if opts.journal == Journal::EarlyReemit {
            Some("early-reemit")
        } else if case == Case::PromoteBeforeGrant {
            Some("promote-before-grant")
        } else if case == (Case::StaleKilled { adopt: true }) {
            Some("adopt-term")
        } else {
            None
        };
        if let Some(p) = plant {
            recv("--plant", p.into());
        }
        if case == (Case::SelfCheck { never: true }) {
            n.extra.push("unprotected-after never".into());
        }
        if weather == Some(crate::weather::Plant::Never) {
            n.extra.push("unprotected-after never".into());
        }
        if case == (Case::OldPrimaryReturns { open: true }) {
            // Only the stream's end on the heal opens the planted gate, after
            // the client ended: never the bound while cut, whose frames the
            // fence drops.
            n.extra.push(format!(
                "unprotected-after {}",
                PLANT_OPEN_TIMEOUT.as_millis() * 2
            ));
        }
        if matches!(case, Case::ReturnsLateAck { .. }) {
            // Past the delayed ack: the old primary's sole claim, refused
            // stale-term, would otherwise end it before the ack arrives.
            n.extra
                .push(format!("unprotected-after {}", ACK_DELAY.as_millis() * 4));
        }
        n
    }

    /// Write both nodes' configs, power on the standby's node and wait
    /// for its receiver, then the primary's, and wait for its guest and
    /// its supervisor's first stored checkpoint.
    fn start(
        &self,
        rig: &mut Rig,
        out: &Path,
        (primary_ram, standby_ram): (&Path, &Path),
        knobs: crate::qemu::Knobs,
    ) -> Result<Started> {
        for (node, role, ram_dir) in [
            (STANDBY, crate::node::Role::Standby, standby_ram),
            (PRIMARY, crate::node::Role::Primary, primary_ram),
        ] {
            let spec = crate::nodes::Spec {
                node,
                role,
                ram_dir,
                knobs,
                supervise: self.supervise.clone(),
                receive: self.receive.clone(),
                extra: self.extra.clone(),
                log_dir: None,
            };
            crate::nodes::write(rig, out, &spec)?;
        }
        let resident_t = bennu_harness::text::now_ns();
        let mut recv = crate::nodes::start(rig, out, STANDBY)?;
        recv.wait_line("listening", SUPERVISOR_TIMEOUT)
            .map_err(|e| format!("{STANDBY} node: {e}"))?;
        let t0 = Instant::now();
        let mut sup = crate::nodes::start(rig, out, PRIMARY)?;
        let boot = rig.wait_booted(PRIMARY, GUEST_IP, knobs, t0)?;
        crate::nodes::check_cmdlines(out)?;
        let first = sup.wait_line("ready", SUPERVISOR_TIMEOUT)?;
        // A node that re-roles moves its VM directory to `-old` (or
        // reclaims it) and its next QEMU dumps into a fresh `emit.pcap`:
        // the hard link keeps the capture of the QEMU that ran the guest.
        let emit = out.join(EMIT_LINK);
        let dump = rig.emit_dump(PRIMARY);
        fs::hard_link(&dump, &emit)
            .map_err(|e| format!("{} -> {}: {e}", dump.display(), emit.display()))?;
        Ok(Started {
            boot,
            install_t: gate_install_stamp(&read(out, "gate.log")?)?,
            emitter: Emitter::Dump(emit),
            resident_t,
            recv,
            sup,
            first,
        })
    }
}

/// The `install` stamp of a gate log. Pure.
fn gate_install_stamp(log: &str) -> Result<u64> {
    log.lines()
        .find_map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
            [t, "install"] => t.parse().ok(),
            _ => None,
        })
        .ok_or_else(|| "gate.log: no install line".to_string())
}

/// TASK-0116's rejoin journeys keep the rig's own assembly: after the
/// journey the rig rejoins the fenced old primary itself, with a
/// supervisor of its own on the promoted standby and its own gate there
/// (`rejoin.rs`), a delta rejoin the node agent does not do (parked by
/// the MVP cut).
fn start_legacy(
    rig: &mut Rig,
    out: &Path,
    (primary_ram, standby_ram): (&Path, &Path),
    knobs: crate::qemu::Knobs,
    mode: crate::rejoin::Mode,
    generation: &Path,
) -> Result<Started> {
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    let boot = rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&primary_file))?;
    let (install_t, emitter) = install_gate(rig, crate::supervisor::GateKind::Queue, false)?;
    rig.gate_hand_over()?;
    let resident_t = start_resident(rig, out, &standby_file, knobs)?;
    let (hb_at, hb_timeout) = (heartbeat_addr(), DETECT_TIMEOUT_MS.to_string());
    let probe_to = probe_addr();
    let standby_vm = out
        .join(format!("vm-{STANDBY}"))
        .to_string_lossy()
        .into_owned();
    let (wit_s, term) = (witness_addr().to_string(), FIRST_TERM.to_string());
    let generation = generation.to_string_lossy().into_owned();
    let mut args = vec![
        "--heartbeat",
        &hb_at,
        "--heartbeat-timeout-ms",
        &hb_timeout,
        "--vm-dir",
        &standby_vm,
        "--witness",
        &wit_s,
        "--term",
        &term,
        "--node",
        STANDBY,
        "--uplink",
        topo::Segment::Up.name(),
        "--probe",
        &probe_to,
        "--journal",
        "yes",
        "--keep-generation",
        &generation,
    ];
    if matches!(mode, crate::rejoin::Mode::Rejoin { delta: true, .. }) {
        // What changes on the promoted standby, from the generation on.
        args.extend(["--track", "yes"]);
    }
    let recv = start_receiver(rig, out, standby_ram, Some(&standby_file), &args)?;
    let sup_args = SupArgs {
        ram: Some(&primary_file),
        capture: Some("cut"),
        plant: None,
        policy: None,
        gate: Some(crate::supervisor::GateKind::Queue.word()),
        epochs: None,
        reference: None,
        victim: None,
        keep_dev: None,
        keep_ram: None,
        crash_point: None,
        heartbeat: true,
        fuse: true,
        frames: true,
        pages: None,
        inflight: None,
        period_ms: None,
        preship: None,
        live_seed: None,
        swapped: None,
        seed_base: None,
        unprotected_after: None,
        background_ms: None,
    };
    let mut sup = start_supervisor(rig, out, primary_ram, &sup_args)?;
    let first = sup.wait_line("ready", SUPERVISOR_TIMEOUT)?;
    Ok(Started {
        boot,
        install_t,
        emitter,
        resident_t,
        recv: Supervisor::wrap(recv, out.join("receiver.stderr")),
        sup,
        first,
    })
}

/// A kept run's protection, written as `protection` (TASK-0136): the
/// witness's lease at the end (a term past the first: the primary went
/// sole), when the supervisor logged `unprotected`, and fault -> the
/// client's next reply. Information; the verdict does not read it.
fn protection_report(out: &Path, scenario: &str, fault_t: u64) -> Result<()> {
    let lease = read(out, "witness-state/lease").and_then(|t| witness::read_state(t.as_bytes()))?;
    let sole_t = stamp_of(&read(out, "supervisor.log")?, "unprotected", "term");
    let next = next_ack(out, fault_t)?;
    let ms = |t: Option<u64>| {
        t.map_or("none".to_string(), |t| {
            format!("{:.1}", t.saturating_sub(fault_t) as f64 / 1e6)
        })
    };
    let text = format!(
        "lease-term {}\nlease-holder {}\nprotected {}\nfault-to-unprotected-ms {}\nfault-to-next-reply-ms {}\n",
        lease.term,
        lease.holder,
        if lease.term == FIRST_TERM {
            "yes"
        } else {
            "no"
        },
        ms(sole_t),
        ms(next)
    );
    write_new(&out.join("protection"), &text)?;
    say(&format!(
        "{scenario}: {}",
        text.trim_end().replace('\n', "; ")
    ));
    Ok(())
}

/// What a case declares as `expect protected` (TASK-0154): whether the
/// witness's term is still the first when the client ended. A failover
/// takes a term (the promoted standby has no standby behind it), and so
/// does a primary that went sole. Pure.
fn protection_expected(
    case: Case,
    weather: Option<(&crate::weather::Case, Option<crate::weather::Plant>)>,
) -> bool {
    match case.outcome() {
        Outcome::Promoted => false,
        _ => match case {
            Case::StandbyKilled { .. }
            | Case::ReceiverKilled { .. }
            | Case::SelfCheck { .. }
            | Case::ReplCut
            | Case::StaleKilled { .. } => false,
            Case::Weather { .. } => weather.is_none_or(|(c, plant)| {
                c.protected || plant == Some(crate::weather::Plant::Never)
            }),
            _ => true,
        },
    }
}

/// Log the witness's lease as its state file holds it now (`lease <term>
/// <holder>`): the witness's own record, read by the rig.
pub(crate) fn log_lease(rig: &mut Rig, out: &Path) -> Result<()> {
    let l = read(out, "witness-state/lease").and_then(|t| witness::read_state(t.as_bytes()))?;
    rig.event(|t| RigEvent::Lease {
        t,
        term: l.term,
        holder: l.holder,
    })
    .map(drop)
}

/// The first line of `<out>/<file>` whose event (after the stamp) is
/// `word`, waiting up to `timeout` for it.
fn wait_log_line(out: &Path, file: &str, word: &str, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(out.join(file)).unwrap_or_default();
        if let Some(l) = text.lines().find(|l| l.split(' ').nth(1) == Some(word)) {
            return Ok(l.to_string());
        }
        if Instant::now() > deadline {
            return Err(format!("{file}: no '{word}' line within {timeout:?}"));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_committed_epochs_and_the_fence() {
        let log = "bennu-receiver-log 1\n5 committed 3 pages 1\n6 applied 3\n9 committed 4 pages \
                   2\n";
        assert_eq!(committed(log), vec![3, 4]);
        let rig = "bennu-rig-log 3\nclock realtime\n10 link-down primary-up\n11 fence primary\n";
        use crate::rig::fence_stamp;
        assert_eq!(fence_stamp(rig, PRIMARY), Some(11));
        assert_eq!(
            fence_stamp("bennu-rig-log 3\n12 fence standby\n", PRIMARY),
            None
        );
        let killed =
            "bennu-rig-log 3\n9 kill primary after-ack 4\n12 note fence-after-kill primary\n";
        assert_eq!(fence_stamp(killed, PRIMARY), Some(12));
    }

    #[test]
    fn timing_is_from_the_fault() {
        let log = "1 x\n1200000 detected last-heartbeat 1\n3000000 granted 2 by w\n";
        let t = render_timing(
            log,
            1_000_000,
            900_000,
            Some(2_000_000),
            4_000_000,
            5_000_000,
            None,
        )
        .unwrap();
        assert!(t.contains("fault-to-last-heartbeat-ms -0.1\n"), "{t}");
        assert!(t.contains("fault-to-detected-ms 0.2\n"), "{t}");
        assert!(t.contains("fault-to-fenced-ms 1.0\n"), "{t}");
        assert!(t.contains("fault-to-granted-ms 2.0\n"), "{t}");
        assert!(t.contains("fault-to-next-reply-ms none\n"), "{t}");
    }
}
