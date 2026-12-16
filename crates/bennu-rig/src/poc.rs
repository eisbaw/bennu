//! PoC-A journeys (TASK-0019, PRD stage 1): full-checkpoint failover with
//! stock QEMU, judged by the acceptance checker and the gate oracle.
//!
//! - `poc`: the reference guest boots on the primary behind the output
//!   gate; the supervisor (`supervisor.rs`, its own process in the
//!   primary's namespace) cuts whole-machine checkpoints (on output, the
//!   default policy) and ships them over the replication link to the receiver
//!   (`receiver.rs`, in the standby's namespace), releasing each epoch's
//!   output only once the standby stored it. On the client's K-th ack the
//!   primary is killed (supervisor, links, QEMU); the standby promotes by
//!   starting QEMU `-S -incoming defer` from its last whole checkpoint,
//!   then `cont`, `promoted`, `announce-self`. Must PASS.
//! - `poc-early-release`: planted, TESTING.md "Guest server / PoC". The
//!   client holds after ack K-1; the rig arms the supervisor, which from
//!   then on releases each epoch right after `cont` and never ships it,
//!   and releases the client. The reply to K leaves in such an epoch and
//!   the kill fires on ack K: between that release and a store that never
//!   came. Must FAIL naming ID K as lost.
//!
//! - `poc-a2`, `poc-a2-early-release` (TASK-0024): the same journeys with
//!   PoC-A2 delta checkpoints (`delta.rs`). Guest RAM is a shared file on
//!   both nodes; the standby QEMU is resident from the start (`-S
//!   -incoming defer`, `x-ignore-shared`, announce off) and the receiver
//!   writes each batch's pages into its RAM file. Promotion: redo the
//!   newest committed batch, load its device state, `cont`, announce.
//! - `poc-a2-oracle`, `poc-a2-drop-page` ([`oracle`]): no failover. The
//!   supervisor stops after a few epochs with the guest stopped at the
//!   last cut; the full-state oracle compares the primary's and the
//!   standby's RAM files and device state. Clean: equal. Planted (one
//!   changed page left out of the last batch): the oracle names exactly
//!   that page's guest address.
//!
//! - `poc-c`, `poc-c-early-release`, `poc-c-ack-before-publication`,
//!   `poc-c-unchecked`, `poc-c-oracle`, `poc-c-clear-dirty-bit` (TASK-0022):
//!   the PoC-A2 journeys and oracle with batches cut in the QEMU fork
//!   (`x-bennu-cut`), the page compare as a cross-check (not in
//!   `-unchecked`). `-ack-before-publication` is planted on the standby:
//!   once armed, the receiver acks each batch on its header and never
//!   publishes it; ID K must be reported lost.
//!
//! - PoC-E (TASK-0050): every run cut in the fork (PoC-C, PoC-D, crash
//!   points) is gated by QEMU's epoch-tagged queue (`filter-bennu`,
//!   `gate_io.rs`) instead of `sch_plug`, which stays on the uplink only
//!   to observe; `-plug` runs keep `sch_plug` for comparison. The gate
//!   oracle's emitter capture is then QEMU's `filter-dump` ahead of the
//!   queue, and every run with a receiver writes `acks` (the standby's own
//!   ack stamps) for it. `poc-e-release-ahead` plants a queue that also
//!   releases the filling epoch on an ack; `poc-e-queue-passthrough`
//!   ([`queue_passthrough`]) one that holds nothing.
//!
//! - `crash-<point>`, `crash-mid-apply-no-redo`, `crash-unreached`
//!   ([`crash_point`], acceptance/crashpoint.expected): PoC-C killed while
//!   a test-only hook holds the supervisor or the receiver at a named
//!   crash point; the standby must activate the whole expected generation.
//!
//! Each run writes `poc` (failover split), `supervisor.log` (per-epoch
//! raw data), `receiver.log`, `gate.log`, `frames`, `gate-verdict` next
//! to the journey evidence.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::gate::{self as gate_oracle, GateLog};
use bennu_harness::rig_log::RigEvent;
use bennu_harness::text::now_ns;

use crate::capture;
use crate::checkpoint::EpochRecord;
use crate::crashpoint::{self, CrashPoint, Side};
use crate::detect;
use crate::gate;
use crate::gate_scenarios::{expect_gate, gate_verdict};
use crate::oracle;
use crate::pcap;
use crate::promote::{self, Monitor, Promotion};
use crate::qmp;
use crate::receiver;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{
    HoldAt, JOURNEY_EXPECTED, POSITIVE_REPLY_TIMEOUT_MS, ensure, harness, journey_case,
    journey_manifest, journey_setup, journey_setup_with, judge_journey, note_kill_latency,
    query_node, query_node_to, say, single_emitter, spawn_journey_client, wait_kill_ack,
};
use crate::supervisor::{GateKind, default_gate};
use crate::topology::{
    self as topo, CLIENT, CLIENT_IP, GUEST_IP, GUEST_MAC, GUEST_PORT, PRIMARY, STANDBY,
};
use crate::trigger;

/// Cut period. The Xen paper (PRD) used ~25 ms; a full 128 MiB checkpoint costs far
/// more than that per cut, so most ticks are skipped anyway (recorded).
pub const PERIOD_MS: u64 = 50;
/// TCP port of the receiver on the standby's replication address.
pub(crate) const RECEIVER_PORT: u16 = 4445;
/// Failure detection (hyp H-34384181, registered before
/// measuring): the supervisor's heartbeat period and the detector's
/// timeout, both below the client's 200 ms RTO floor, and the liveness
/// bound on last heartbeat -> promoted (the standby's first RARP) that each
/// detection journey asserts.
pub const HEARTBEAT_MS: u64 = crate::timers::HEARTBEAT.as_millis() as u64;
pub const DETECT_TIMEOUT_MS: u64 = crate::timers::HOLDER_TIMEOUT.as_millis() as u64;
pub const PROMOTED_BOUND_MS: u64 = 250;
/// Bounds the supervisor's start up to its first stored checkpoint, and
/// the wait for the planted epoch.
pub(crate) const SUPERVISOR_TIMEOUT: Duration = Duration::from_secs(30);
/// PoC-A2 oracle runs: epochs before the supervisor stops (the first is
/// the seed with all of RAM).
const ORACLE_EPOCHS: u64 = 4;
/// The shared RAM file on each node's tmpfs, and the device-state file.
pub(crate) const RAM: &str = "guest.ram";
const DEVSTATE: &str = "devstate";
pub(crate) const ANNOUNCE_OFF: &str =
    r#"{"execute": "migrate-set-parameters", "arguments": {"announce-rounds": 0}}"#;
/// Bounds the promoted QEMU's load of the checkpoint.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const POLL: Duration = Duration::from_millis(1);

/// Which PoC a journey runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// PoC-A: whole-machine checkpoints, standby QEMU started at promotion.
    A,
    /// PoC-A2: delta batches into a resident standby.
    A2,
    /// PoC-C: batches cut by the fork's `x-bennu-cut` into the same
    /// resident standby; `cross_check`: the PoC-A2 page compare on every
    /// cut, failing on a changed page the batch lacks.
    C { cross_check: bool },
    /// PoC-D: PoC-C with the cross-check, cut under this `--policy`
    /// (`policy.rs`) instead of the default, output; `plug`: behind
    /// `sch_plug` (netlink) instead of the in-QEMU queue, for comparison.
    D { policy: &'static str, plug: bool },
}

impl Variant {
    /// The supervisor's `--capture` (`None`: full checkpoints).
    pub(crate) fn capture(self) -> Option<&'static str> {
        match self {
            Variant::A => None,
            Variant::A2 => Some("delta"),
            Variant::C { cross_check: false } => Some("cut"),
            Variant::C { cross_check: true } | Variant::D { .. } => Some("cut-checked"),
        }
    }

    /// The supervisor's `--policy` (`None`: its default, output-bg).
    fn policy(self) -> Option<&'static str> {
        match self {
            Variant::D { policy, .. } => Some(policy),
            _ => None,
        }
    }

    /// The output gate: the supervisor's default for the capture mode.
    pub(crate) fn gate(self) -> GateKind {
        match self {
            Variant::D { plug: true, .. } => GateKind::Netlink,
            _ => default_gate(self.capture()),
        }
    }
}

/// Where the gate oracle sees the guest's frames before the gate.
pub(crate) enum Emitter {
    /// A capture on the node's tap (`sch_plug` gates the uplink).
    Tap(String),
    /// QEMU's `filter-dump` ahead of the in-QEMU queue (pcap file).
    Dump(PathBuf),
}

/// Gate the primary with `kind` (the plant `passthrough`: a queue that
/// holds nothing), and start the emitter capture. Returns the install
/// stamp and where the emitter capture is.
pub(crate) fn install_gate(
    rig: &mut Rig,
    kind: GateKind,
    passthrough: bool,
) -> Result<(u64, Emitter)> {
    if kind == GateKind::Queue {
        let t = rig.gate_install_queue(PRIMARY, gate::LIMIT_BYTES, passthrough)?;
        return Ok((t, Emitter::Dump(rig.emit_dump(PRIMARY))));
    }
    ensure(!passthrough, || {
        "a passthrough plant needs the queue".into()
    })?;
    let label = rig.start_node_capture(PRIMARY, GUEST_PORT)?;
    let t = rig.gate_install(PRIMARY, gate::LIMIT_BYTES)?;
    Ok((t, Emitter::Tap(label)))
}

/// Once the captures stopped: the gate oracle's evidence and verdict.
/// Writes `acks` from `receiver.log` when there is one (the standby's own
/// stamps, which the oracle then judges against), then [`gate_verdict`].
/// Returns the verdict text and the oracle's exit code.
pub(crate) fn judge_gate(
    rig: &Rig,
    harness: &Path,
    out: &Path,
    emitter: &Emitter,
    install_t: u64,
) -> Result<(String, Option<i32>)> {
    match fs::read_to_string(out.join("receiver.log")) {
        Ok(log) => {
            // Re-protected runs (TASK-0138): the later standbys' acks, in
            // the directories their node agent gave them (`standby-<k>`,
            // k from 2), come after the first one's (their epochs did).
            let mut acks = receiver::acks_of_log(&log);
            for k in 2.. {
                match fs::read_to_string(out.join(format!("{STANDBY}-{k}/receiver.log"))) {
                    Ok(l) => acks.extend(receiver::acks_of_log(&l)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Err(e) => return Err(format!("{STANDBY}-{k}/receiver.log: {e}")),
                }
            }
            write_new(&out.join("acks"), &gate_oracle::Acks::render(&acks))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("receiver.log: {e}")),
    }
    let dumped;
    let emit: &[pcap::Frame] = match emitter {
        Emitter::Tap(label) => rig.captured(label)?,
        Emitter::Dump(p) => {
            dumped = pcap::parse(&fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?)
                .map_err(|e| format!("{}: {e}", p.display()))?;
            &dumped
        }
    };
    let (_, text, exit) = gate_verdict(rig, harness, out, emit, install_t)?;
    Ok((text, exit))
}

/// What a journey does besides the plain failover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Clean,
    /// Planted: epochs released before the standby holds them.
    EarlyRelease,
    /// Planted (PoC-C): once armed, the standby acknowledges each batch
    /// when its header arrives and never publishes it.
    AckBeforePublication,
    /// Fault (PoC-A2): the kill lands while a batch is half sent; the
    /// standby must promote the generation before it.
    KillMidShip,
    /// Planted (PoC-D, policy output): the client holds after ack K; the
    /// supervisor's output trigger is blinded; the client's next
    /// transaction leaves a reply in the gate that triggers no cut. The
    /// stall watchdog must report the stalled epoch and end the
    /// supervisor; then the primary is killed and the standby promoted.
    BlindTrigger,
    /// PoC-C: after the PASS failover the promoted guest is rebooted
    /// (`set-action` reboot=reset, `system_reset`) and must boot again from
    /// the ROMs the seed shipped, then serve a fresh client.
    Reboot,
    /// PoC-C (TASK-0056): the protected primary's guest reboots
    /// (`system_reset`) after the seed and before the client starts; the
    /// cuts must go on (the reset rewrites the non-shared blocks, which
    /// the next cut ships again). Then as [`Mode::Reboot`]; besides, the
    /// promoted standby's non-shared blocks must equal the primary's read
    /// just before the kill. With `plant_rom` (`--plant reship-rom-byte`)
    /// they must differ in exactly the byte flipped in the re-shipped copy.
    RebootProtected {
        plant_rom: bool,
    },
    /// Planted (PoC-C): every batch's device state has one field changed
    /// before the seal (`--plant dev-field`); the device-state compare at
    /// promotion must name exactly that field.
    DevField,
    /// Planted (PoC-E, periodic): the client holds after ack K-1; the
    /// supervisor's next release asks QEMU to release the filling epoch
    /// too (`--plant release-ahead`); once it did, the client is
    /// released. Reply K leaves before any cut holds it; the kill fires
    /// on ack K. Must FAIL naming ID K, and the gate oracle must see it.
    ReleaseAhead,
    /// PoC-D, policy output-bg: the client holds after ack K, so the
    /// guest is silent; the kill waits for [`QUIET_BACKGROUND`] background
    /// batches. The standby must promote a background batch, no older than
    /// the last one seen; the client is released after promotion.
    BackgroundQuiet,
    /// PoC-C, failure detection: the supervisor sends heartbeats, the
    /// receiver's detector promotes the standby on their loss, through the
    /// witness's grant (its fence of the killed primary is the note
    /// `fence-after-kill`). The rig only
    /// pulls the power ([`Rig::kill_node_frozen`]) and derives `promoted`
    /// from the standby's first RARP in the capture; last heartbeat -> promoted must
    /// stay within [`PROMOTED_BOUND_MS`].
    Detect,
    /// The path that ships (TASK-0083): PoC-C without the cross-check and
    /// without `--keep-dev`, so every cut is fused and asks for no vmdesc,
    /// promoted by the standby's detector as in [`Mode::Detect`]; no
    /// device-state compare at promotion (it needs the vmdesc). With
    /// `fail_fused` the client holds after ack K-1, the rig arms
    /// `--plant fail-fused` and releases it: the next fused cut fails (the
    /// fork resumes the VM) and is retried fused; the standby must promote
    /// that epoch or a later
    /// one. Both: the standby QEMU must have loaded a stream without vmdesc.
    Production {
        fail_fused: bool,
    },
    /// Planted (PoC-C): every cut leaves virtio-net's per-queue state of
    /// the TX queue on out of the device state (`--plant drop-vq`). Both
    /// sides of the device-state compare are saved by the same code, so it
    /// sees the plant only through the standby's load: with the ring
    /// addresses zero it reads the avail index from guest address 2 (the
    /// real-mode IVT, 0xf000), finds it inconsistent and marks the device
    /// broken. The promoted guest cannot send: the journey must fail.
    DropVq,
    /// Planted (PoC-C, TASK-0135): the queue is switched on before the
    /// second cut instead of the first (`--plant late-hold`), so the
    /// client's replies in the epoch after the first cut leave unheld.
    /// The gate oracle must give `early-frame` for that epoch.
    LateHold,
}

impl Mode {
    /// The standby promotes itself on a heartbeat timeout.
    fn detects(self) -> bool {
        matches!(self, Mode::Detect | Mode::Production { .. })
    }
}

/// What a production-path run varies besides the [`Mode`] (TASK-0088's
/// candidates): the guest workload, unfused cuts, the cut policy, and the
/// client's kill point (`None`: the seed's).
#[derive(Debug, Clone, Copy, Default)]
pub struct Ship {
    pub knobs: crate::qemu::Knobs,
    pub unfused: bool,
    pub policy: Option<&'static str>,
    pub kill_after_ack: Option<u64>,
    /// Eval runs: `(candidate, workload)`; the run also writes `measure`
    /// over the client's acks up to the kill ack, for `eval-report`.
    pub eval: Option<(&'static str, &'static str)>,
    /// The control runs: the client's `rto_min`, ms.
    pub client_rto_min_ms: Option<u32>,
    /// Run as a fence journey on the isolated primary (`fence.rs`), with
    /// PoC-J's journal or without.
    pub isolate: Option<crate::fence::Journal>,
    /// PoC-H: `--pages` (`None`: raw).
    pub pages: Option<&'static str>,
    /// A shaped replication link (rate and delay), replacing the seed's
    /// drawn delay; recorded in the run's `schedule`.
    pub link: Option<crate::schedule::Netem>,
    /// PoC-G: `--inflight` (`None`: one batch in flight).
    pub inflight: Option<u64>,
    /// PoC-G journeys: two batches in flight made deterministic, and the
    /// planted release of E+1 on the ack of E.
    pub pipelined: Option<Pipelined>,
    /// PoC-F: pre-ship retention tau, ms ([`preship_arg`]; `None`: no
    /// pre-ship rounds).
    pub tau_ms: Option<u64>,
    /// output-bg's background interval, ms (`None`: the default).
    pub background_ms: Option<u64>,
    /// PoC-I: the receiver hard-links each committed record into an
    /// archive log (`archive.rs`); the run then measures the log.
    pub archive: bool,
    /// TASK-0061: stall the standby with the egress queue bounded.
    pub taildrop: Option<TailDrop>,
    /// TASK-0127: live seed passes before the first cut (`None`: none).
    pub live_seed: Option<u8>,
    /// TASK-0141: replication, heartbeats and probe through a WireGuard
    /// tunnel ([`crate::tunnel`]).
    pub wg: bool,
    /// TASK-0175: the drawn faults replaced by one flap of `primary-wit`,
    /// cut on ack .0 and restored on ack .1 (or on time, [`crate::schedule::FLAP_MAX`]).
    pub witness_flap: Option<(u64, u64)>,
}

/// Clean rounds before a pre-shipped page is due: the 2-bit counter's
/// middle value, so a round is tau / 2.
pub const PRESHIP_ROUNDS: u64 = 2;

/// `--preship R,K` for a retention `tau_ms` (R = tau / K, at least 1 ms).
/// Pure.
pub fn preship_arg(tau_ms: u64) -> String {
    format!("{},{PRESHIP_ROUNDS}", (tau_ms / PRESHIP_ROUNDS).max(1))
}

/// PoC-G journeys (`pocg-*`): cut periodic every [`POCG_PERIOD_MS`], the
/// primary's replication egress delayed [`POCG_DELAY_US`] one way (netem
/// in its namespace, so a batch still queued there meets the kill's cut),
/// K = 2. E+1 is cut a period after E, so at the ack of E it is in the
/// primary's queue and arrives one period later: the window in which the
/// kill must cut the link. The rig's client ack to link cut is a few ms
/// on a quiet host; about 460 ms was seen at load 116 (with a 300 ms
/// period, the plant then went void), hence a whole second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pipelined {
    /// `--plant release-next`.
    pub release_next: bool,
}

const POCG_PERIOD_MS: u64 = 1000;
const POCG_DELAY_US: u64 = 1_200_000;
/// The kill ack of the PoC-G journeys: early, as each transaction waits
/// about one delay and part of a period.
const POCG_KILL_ACK: u64 = 6;
const _: () = assert!(POCG_DELAY_US > POCG_PERIOD_MS * 1000);

/// The standby QEMU's word that the stream it loaded had no vmdesc.
const NO_VMDESC: &str = "Expected vmdescription section";

/// [`Mode::BackgroundQuiet`]: background batches acknowledged before the kill.
const QUIET_BACKGROUND: usize = 2;
/// Bounds the detector's promotion, from the kill to the receiver's exit.
pub(crate) const DETECT_PROMOTE_TIMEOUT: Duration = Duration::from_secs(30);

pub fn run(out: &Path, seed: u64, scenario: &str, mode: Mode, variant: Variant) -> Result<()> {
    run_with(
        out,
        seed,
        scenario,
        scenario,
        mode,
        variant,
        Ship::default(),
    )
}

/// `case`: the scenario whose `journey.expected` and `gate.expected`
/// lines judge the run (an eval run is judged as `poc-c-production`).
fn run_with(
    out: &Path,
    seed: u64,
    scenario: &str,
    case: &str,
    mode: Mode,
    variant: Variant,
    ship: Ship,
) -> Result<()> {
    // Plants the rig arms while the client holds after ack K-1, so that
    // the reply to K is the one they let out early.
    let planted = matches!(
        mode,
        Mode::EarlyRelease | Mode::AckBeforePublication | Mode::ReleaseAhead
    );
    // Armed the same way, but a fault the run must survive.
    let fail_fused = mode == Mode::Production { fail_fused: true };
    let production = matches!(mode, Mode::Production { .. });
    let want = journey_case(JOURNEY_EXPECTED, case)?;
    // The client's TCP retransmits drive the next reply after failover;
    // the positive control's timeout leaves room for several of them.
    let reply_timeout_ms = POSITIVE_REPLY_TIMEOUT_MS;
    let hold = match mode {
        Mode::Clean
        | Mode::Reboot
        | Mode::RebootProtected { .. }
        | Mode::DevField
        | Mode::DropVq
        | Mode::LateHold
        | Mode::Detect
        | Mode::Production { fail_fused: false } => HoldAt::None,
        Mode::EarlyRelease
        | Mode::AckBeforePublication
        | Mode::ReleaseAhead
        | Mode::Production { fail_fused: true } => HoldAt::BeforeKillAck,
        // Quiet from ack K on, so the stalled batch is the one in flight
        // at the kill and the client resumes only after promotion.
        Mode::KillMidShip | Mode::BlindTrigger | Mode::BackgroundQuiet => HoldAt::KillAck,
    };
    // TASK-0061: the client waits at the stall until the queue is full.
    let hold = match ship.taildrop {
        Some(_) => HoldAt::At(TAILDROP_STALL_ACK),
        None => hold,
    };
    let sched = journey_setup_with(out, seed, scenario, reply_timeout_ms, hold, |s| {
        if ship.taildrop.is_some() {
            // Its own fault: the stall; the kill is the only other one.
            s.faults.clear();
        }
        if let Some(k) = ship.kill_after_ack {
            s.transactions = k + (s.transactions - s.kill_after_ack);
            s.kill_after_ack = k;
        }
        if let Some((cut, restore)) = ship.witness_flap {
            use crate::schedule::{Action, Fault};
            let l = || "primary-wit".to_string();
            s.faults = vec![
                Fault {
                    after_ack: cut,
                    action: Action::Cut(l()),
                },
                Fault {
                    after_ack: restore,
                    action: Action::Restore(l()),
                },
            ];
        }
        if let Some(l) = ship.link {
            s.repl_netem = l;
        }
        if ship.pipelined.is_some() {
            // Its own one-way delay instead (below).
            s.repl_netem = crate::schedule::Netem {
                delay_us: 0,
                rate_mbit: None,
            };
        }
    })?;
    let mut rig = Rig::build(out)?;
    if ship.wg {
        crate::tunnel::up(&mut rig)?;
    }
    if let Some(ms) = ship.client_rto_min_ms {
        rig.client_rto_min(ms)?;
    }
    let harness = harness(&rig)?;
    let ram_tmpfs = ship.knobs.machine.tmpfs_size();
    let primary_ram = rig.mount_tmpfs_sized("primary-ram", &ram_tmpfs)?;
    // PoC-I: the log keeps every record, many times RAM under the writer.
    let standby_ram = if ship.archive {
        rig.mount_tmpfs_sized("standby-ram", crate::poci::ARCHIVE_TMPFS)?
    } else {
        rig.mount_tmpfs_sized("standby-ram", &ram_tmpfs)?
    };
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    let shared = variant != Variant::A;
    let (primary_shared, standby_shared) = (
        shared.then_some(primary_file.as_path()),
        shared.then_some(standby_file.as_path()),
    );
    // A benchmark's work on the host clock, for the eval report; until the
    // run ends (the guest stops reporting at the kill).
    let _stamper = match (ship.eval, ship.knobs.bench) {
        (Some(_), Some(_)) => Some(crate::bench::Stamper::start(
            out.join(format!("vm-{PRIMARY}")).join(crate::qemu::CONSOLE),
            out.join(crate::bench::WORK_LOG),
        )?),
        _ => None,
    };
    let boot = rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, ship.knobs, primary_shared)?;
    let gate_kind = variant.gate();
    let (install_t, emitter) = install_gate(&mut rig, gate_kind, false)?;
    // TASK-0135: how long the guest's output waits across the seed;
    // started after the install, whose window would make an echo reply
    // an unknown frame (FORMATS.md "Gate gaps").
    let pinger = match ship.live_seed {
        Some(_) => Some(start_seed_pinger(&mut rig, out)?),
        None => None,
    };
    if let Some(td) = ship.taildrop {
        set_queue_bound(&mut rig, td.filter_bound())?;
    }
    rig.gate_hand_over()?;
    let manifest = journey_manifest(out, &harness, &sched, &[STANDBY], None)?;
    if ship.pipelined.is_some() {
        // Before the supervisor connects: heartbeats share the link, and a
        // delay that starts mid-stream is a gap the detector would see.
        rig.delay_from_node("primary-repl", POCG_DELAY_US)?;
    } else if sched.repl_netem.rate_mbit.is_some() {
        rig.shape("primary-repl", sched.repl_netem)?;
    } else if sched.repl_netem.delay_us > 0 {
        rig.netem("primary-repl", sched.repl_netem.delay_us)?;
    }
    let resident_t = match variant {
        Variant::A => None,
        Variant::A2 | Variant::C { .. } | Variant::D { .. } => {
            Some(start_resident(&mut rig, out, &standby_file, ship.knobs)?)
        }
    };
    let (hb_at, hb_timeout) = (heartbeat_addr(), DETECT_TIMEOUT_MS.to_string());
    let probe_to = probe_addr();
    let standby_vm = out
        .join(format!("vm-{STANDBY}"))
        .to_string_lossy()
        .into_owned();
    let detect_args = [
        "--heartbeat",
        &hb_at,
        "--heartbeat-timeout-ms",
        &hb_timeout,
        "--vm-dir",
        &standby_vm,
        // Confirm a timeout with the primary kernel's answer (TASK-0113).
        "--probe",
        &probe_to,
    ];
    // A detector promotes only through the witness's grant (TASK-0092).
    let witness_args = if mode.detects() {
        Some(crate::fence::start_witness_for_detector(&mut rig, out)?)
    } else {
        None
    };
    let archive_dir = standby_ram.join(crate::poci::ARCHIVE_DIR);
    let archive_arg = archive_dir.to_string_lossy().into_owned();
    let mut receiver_args: Vec<&str> = match (mode, &witness_args) {
        (Mode::AckBeforePublication, _) => vec!["--plant", "ack-before-publication"],
        (_, Some((_, w))) => detect_args
            .iter()
            .copied()
            .chain(w.iter().map(String::as_str))
            .collect(),
        _ => vec![],
    };
    if witness_args.is_some() && !production {
        // The detector promotes; the device-state compare reads its resave.
        receiver_args.extend(["--resave", "yes"]);
    }
    if ship.archive {
        if variant == Variant::A {
            return Err(format!("{scenario}: the log needs delta batches"));
        }
        receiver_args.extend(["--archive", archive_arg.as_str()]);
    }
    let mut recv = start_receiver(&mut rig, out, &standby_ram, standby_shared, &receiver_args)?;
    // The primary's side of the device-state compare at promotion.
    let keep_dir = primary_ram.join("dev");
    let preship = ship.tau_ms.map(preship_arg);
    let sup_args = SupArgs {
        ram: primary_shared,
        capture: variant.capture(),
        plant: match mode {
            Mode::Clean
            | Mode::AckBeforePublication
            | Mode::Reboot
            | Mode::RebootProtected { plant_rom: false }
            | Mode::BackgroundQuiet
            | Mode::Detect => None,
            Mode::Production { fail_fused: false } => ship
                .pipelined
                .is_some_and(|p| p.release_next)
                .then_some("release-next"),
            Mode::Production { fail_fused: true } => Some("fail-fused"),
            Mode::EarlyRelease => Some("early-release"),
            Mode::KillMidShip => Some("stall-mid-ship"),
            Mode::BlindTrigger => Some("blind-trigger"),
            Mode::DevField => Some("dev-field"),
            Mode::RebootProtected { plant_rom: true } => Some("reship-rom-byte"),
            Mode::DropVq => Some("drop-vq"),
            Mode::LateHold => Some("late-hold"),
            Mode::ReleaseAhead => Some("release-ahead"),
        },
        // The stall, and the planted release ahead, need a cut while the
        // client holds, when the guest is quiet: output would never cut.
        policy: if matches!(mode, Mode::KillMidShip | Mode::ReleaseAhead) {
            Some("periodic")
        } else {
            ship.policy.or(variant.policy())
        },
        gate: Some(gate_kind.word()),
        epochs: None,
        reference: None,
        victim: None,
        // Production: no device compare, so no vmdesc in the stream.
        keep_dev: (shared && !production).then_some(keep_dir.as_path()),
        keep_ram: None,
        crash_point: None,
        heartbeat: mode.detects(),
        fuse: !ship.unfused,
        frames: false,
        pages: ship.pages,
        inflight: ship.inflight,
        period_ms: ship.pipelined.map(|_| POCG_PERIOD_MS),
        preship: preship.as_deref(),
        live_seed: ship.live_seed,
        swapped: None,
        seed_base: None,
        unprotected_after: None,
        background_ms: ship.background_ms,
    };
    let mut sup = start_supervisor(&mut rig, out, &primary_ram, &sup_args)?;
    let first = sup.wait_line("ready", SUPERVISOR_TIMEOUT)?;
    if let Some(p) = pinger {
        stop_seed_pinger(p, out)?;
    }
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "seed {seed}, {scenario}: guest booted on {PRIMARY} in {} ms; gate {} installed; \
             supervisor policy {}, first checkpoint stored: {first}",
            boot.as_millis(),
            gate_kind.word(),
            sup_args.policy.map_or_else(
                || format!("{} (default)", crate::policy::DEFAULT),
                |p| if p == "periodic" {
                    format!("periodic {} ms", sup_args.period_ms.unwrap_or(PERIOD_MS))
                } else {
                    p.to_string()
                }
            )
        ),
    })?;
    if matches!(mode, Mode::RebootProtected { .. }) {
        reboot_primary(&mut rig, out, &mut sup)?;
    }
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
    let armed_t = if planted || fail_fused {
        // The client holds after ack K-1. Arm the plant and release the
        // client only once the supervisor confirmed: transaction K is
        // sent after that, so the epoch carrying its reply is planted
        // (the supervisor reads the flag after the guest stopped).
        let mut pre = sched.clone();
        pre.kill_after_ack -= 1;
        if let Err(e) = wait_kill_ack(&mut rig, &mut client, out, &pre) {
            return Err(sup.explain(e));
        }
        let armed = match mode {
            Mode::AckBeforePublication => arm_receiver(&mut recv, out, "ack-before-publication")?,
            Mode::ReleaseAhead => {
                let armed = sup.arm("release-ahead")?;
                // The supervisor holds the release of epoch E until the
                // reply to K waits in E+1; the planted release lets it out.
                let l = sup.wait_line("release-ahead-wait", SUPERVISOR_TIMEOUT)?;
                write_new(&release, "released\n")?;
                let p = sup.wait_line("planted-release-ahead", SUPERVISOR_TIMEOUT)?;
                say(&format!("{scenario}: supervisor {l}, client released, {p}"));
                armed
            }
            Mode::Production { fail_fused: true } => sup.arm("fail-fused")?,
            _ => sup.arm("early-release")?,
        };
        if !release.exists() {
            write_new(&release, "released\n")?;
        }
        Some(armed)
    } else {
        None
    };
    // The faults fired already in the planted run (all before ack K-1).
    let mut rest = sched.clone();
    if planted || fail_fused {
        rest.faults.clear();
    }
    // TASK-0061: the standby stalls while the guest's UDP stream fills the
    // queue; the run goes on to the kill once the acks resume.
    let taildrop = match ship.taildrop {
        Some(td) => match stall_standby(&mut rig, &mut client, out, &rest, recv.id(), &release, td)
        {
            Ok(seen) => Some(seen),
            Err(e) => return Err(sup.explain(e)),
        },
        None => None,
    };
    let trigger = match wait_kill_ack(&mut rig, &mut client, out, &rest) {
        Ok(a) => a,
        Err(e) => return Err(sup.explain(e)),
    };
    if let Some(st) = client.try_wait().map_err(|e| format!("client: {e}"))? {
        return Err(format!("client ended ({st}) before the kill"));
    }
    // TASK-0061: what the filter dropped over the run, read while QEMU
    // lives; every missing frame at the switch must be one of them.
    let dropped_at_kill = match ship.taildrop {
        Some(_) => Some(queue_state(&mut rig)?.dropped_packets),
        None => None,
    };
    // PoC-G: what the supervisor shipped and released before the kill.
    let pipelined_lines = ship.pipelined.map(|_| sup.drain_lines());
    // The fused cut armed before K failed and was retried before reply K
    // could leave: its epoch.
    let failed_fused = if fail_fused {
        let l = sup.wait_line("planted-fail-fused", SUPERVISOR_TIMEOUT)?;
        say(&format!("{scenario}: supervisor {l}, retried"));
        Some(stalled_epoch(&l)?)
    } else {
        None
    };
    // Kill mid-transfer: the client holds after ack K; the next batch is
    // sent half way and the supervisor hangs there.
    let stalled = if mode == Mode::KillMidShip {
        sup.arm("stall-mid-ship")?;
        let l = sup.wait_line("stalled", SUPERVISOR_TIMEOUT)?;
        say(&format!(
            "{scenario}: supervisor {l}; killing the primary now"
        ));
        Some(stalled_epoch(&l)?)
    } else {
        None
    };
    // Background while quiet: the client holds after ack K; wait for the
    // background batches before pulling the power.
    let quiet_bg = if mode == Mode::BackgroundQuiet {
        match background_after(out, trigger.t, QUIET_BACKGROUND) {
            Ok(e) => {
                say(&format!(
                    "{scenario}: background batch {e} acknowledged while the client is quiet; \
                     killing the primary now"
                ));
                Some(e)
            }
            Err(e) => return Err(sup.explain(e)),
        }
    } else {
        None
    };
    // Blind trigger: the client holds after ack K. Blind the output
    // trigger, then release the client: its next reply waits in the gate
    // and triggers no cut. The watchdog must name the stalled epoch and
    // end the supervisor with an error.
    let blind = if mode == Mode::BlindTrigger {
        sup.arm("blind-trigger")?;
        write_new(&release, "released\n")?;
        let l = sup.wait_line("stalled-epoch", SUPERVISOR_TIMEOUT)?;
        let (e, frames) = stalled_report(&l)?;
        let st = sup.wait_exit(SUPERVISOR_TIMEOUT)?;
        let err = fs::read_to_string(&sup.stderr).unwrap_or_default();
        ensure(
            !st.success() && frames > 0 && err.contains(&format!("stalled epoch {e}:")),
            || {
                format!(
                    "blind trigger not reported as a stalled epoch: {l}; supervisor {st}: {err}"
                )
            },
        )?;
        say(&format!(
            "{scenario}: supervisor {l}, exited {st}; killing the primary now"
        ));
        Some(e)
    } else if mode.detects() {
        // The supervisor sends the heartbeats: it lives until the cut
        // (kill_node_frozen); the frozen QEMU releases nothing.
        None
    } else {
        // Pull the power: the supervisor first, so no release can follow
        // the cut (released frames would reach the switch-side capture
        // after the kill), then links and QEMU.
        sup.kill()?;
        None
    };
    let early_t = first_early_release(&rig.gate_log_path())?;
    if mode == Mode::AckBeforePublication {
        let acked = first_planted_ack(&read(out, "receiver.log")?)?;
        ensure(acked.is_some_and(|a| a < trigger.t), || {
            format!(
                "plant void: ack {} at {} does not follow an ack before publication ({acked:?})",
                trigger.seq, trigger.t
            )
        })?;
    } else if mode == Mode::EarlyRelease {
        ensure(early_t.is_some_and(|r| r < trigger.t), || {
            format!(
                "plant void: ack {} at {} does not follow an early release ({early_t:?})",
                trigger.seq, trigger.t
            )
        })?;
    }
    // The primary's non-shared blocks, read last before the kill: after
    // the reboot's firmware ran nothing rewrites them.
    let primary_blocks = if matches!(mode, Mode::RebootProtected { .. }) {
        Some(node_blocks(&mut rig, PRIMARY, &primary_ram)?)
    } else {
        None
    };
    let kill_t = if mode.detects() {
        rig.kill_node_frozen(PRIMARY, Some(trigger.seq))?
    } else {
        rig.kill_node(PRIMARY, Some(trigger.seq))?
    };
    let dead_t = now_ns();
    note_kill_latency(&mut rig, trigger, kill_t)?;
    let (mut p, detection) = if mode.detects() {
        let st = sup.end()?;
        say(&format!("{scenario}: supervisor ended: {st}"));
        // The rig promotes nothing: the standby's detector does, then exits.
        let (p, heard) = detected_promotion(out, &mut recv, &standby_ram, !production)?;
        (p, Some(heard))
    } else {
        let p = match variant {
            Variant::A => promote(&mut rig, out, &mut recv, &standby_ram, !production)?,
            Variant::A2 | Variant::C { .. } | Variant::D { .. } => promote_resident(
                &mut rig,
                &mut recv,
                &standby_ram,
                &standby_file,
                variant != Variant::A2,
                &out.join("receiver.log"),
                None,
                !production,
            )?,
        };
        (p, None)
    };
    if let Some(e) = blind {
        // The stalled epoch was never cut: the standby holds the one before.
        ensure(p.epoch + 1 == e, || {
            format!("epoch {e} stalled in the gate, but promoted {}", p.epoch)
        })?;
    }
    if let Some(e) = stalled {
        // The half-sent batch never became promotable.
        ensure(p.epoch + 1 == e, || {
            format!(
                "killed while batch {e} was half sent, but promoted {}",
                p.epoch
            )
        })?;
        write_new(&release, "released\n")?;
        say(&format!(
            "{scenario}: promoted batch {} (batch {e} was half sent); client released",
            p.epoch
        ));
    }
    if let Some(seen) = quiet_bg {
        let cut = epoch_records(out)?
            .into_iter()
            .find(|r| r.epoch == p.epoch)
            .ok_or_else(|| format!("supervisor.log: no promoted epoch {}", p.epoch))?;
        ensure(
            p.epoch >= seen && cut.trigger.as_deref() == Some("background"),
            || {
                format!(
                    "promoted epoch {} (cut by {:?}), want a background batch no older than {seen}",
                    p.epoch, cut.trigger
                )
            },
        )?;
        write_new(&release, "released\n")?;
        say(&format!(
            "{scenario}: promoted background batch {}; client released",
            p.epoch
        ));
    }
    if let Some(e) = failed_fused {
        // The retried batch covers E: promoting E or later loses nothing.
        ensure(p.epoch >= e, || {
            format!(
                "the fused cut of epoch {e} failed and was retried, but promoted {}",
                p.epoch
            )
        })?;
    }
    if let (Some(pl), Some(lines)) = (ship.pipelined, &pipelined_lines) {
        let seen = pipelined_seen(lines)?;
        say(&format!(
            "{scenario}: before the kill: newest shipped {}, at most {} in flight, planted \
             releases {}; promoted {}",
            seen.newest_sent, seen.max_inflight, seen.planted, p.epoch
        ));
        // The precondition: two in flight did happen, and the kill caught
        // a batch shipped and not committed.
        ensure(seen.max_inflight >= 2 && seen.newest_sent > p.epoch, || {
            format!(
                "never two batches in flight before the kill, or none in flight at it: \
                 newest shipped {}, at most {} in flight, promoted {}",
                seen.newest_sent, seen.max_inflight, p.epoch
            )
        })?;
        ensure(pl.release_next == (seen.planted > 0), || {
            format!(
                "plant release-next {}, but {} planted release(s) before the kill",
                pl.release_next, seen.planted
            )
        })?;
    }
    if let Some(t) = resident_t {
        // AC: the promoted QEMU process was started before the kill.
        ensure(t < kill_t, || {
            format!("resident standby started at {t}, not before the kill at {kill_t}")
        })?;
    }
    let status = client.wait().map_err(|e| format!("client wait: {e}"))?;
    say(&format!(
        "{scenario}: seed {seed}: killed after ack {} of {}, {STANDBY} promoted from checkpoint \
         {} ({} bytes); client {status}",
        trigger.seq, sched.transactions, p.epoch, p.bytes
    ));
    query_node(&mut rig, &harness, out, STANDBY, None)?;
    let seen = rig.stop_captures()?;
    rig.write_guest_frames(&seen, &[PRIMARY, STANDBY])?;
    if mode.detects() {
        p.promoted = observe_promotion(&mut rig, &seen)?;
    }
    let tk = capture::takeover(&seen, GUEST_MAC, CLIENT_IP, STANDBY, kill_t);
    let client_ack = trigger::scan(&read(out, "client.log")?)
        .acks
        .iter()
        .find(|a| a.t > kill_t)
        .map(|a| a.t);
    let times = Times {
        resident: resident_t,
        trigger,
        armed: armed_t,
        early_release: early_t,
        kill: kill_t,
        dead: dead_t,
        client_next_ack: client_ack,
    };
    let mut text = render(&times, &p, &tk);
    if let Some(heard) = &detection {
        text.push_str(&render_detection(&times, &p, heard));
    }
    write_new(&out.join("poc"), &text)?;
    if let Some((candidate, workload)) = ship.eval {
        let acks = trigger::scan(&read(out, "client.log")?).acks;
        let start = acks.first().map_or(trigger.t, |a| a.t);
        let n = acks.iter().filter(|a| a.t <= trigger.t).count();
        write_new(
            &out.join("measure"),
            &format!(
                "bennu-measure 1\npolicy {}\nworkload {workload}\ngate {}\nwindow-start-t {start}\n\
                 window-end-t {}\nacks {n}\ncandidate {candidate}\nlink {}\n",
                sup_args.policy.unwrap_or(crate::policy::DEFAULT),
                gate_kind.word(),
                trigger.t,
                sched.repl_netem.label(),
            ),
        )?;
        if ship.archive {
            crate::poci::measure_log(out, &archive_dir, p.epoch)?;
        }
    }
    say(&format!(
        "{scenario}: failover split\n{}",
        split_lines(&text)
    ));

    let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
    single_emitter(&seen)?;
    ensure(tk.first_frame_t.is_none_or(|t| t >= kill_t), || {
        format!(
            "{STANDBY} emitted at {:?}, before the kill at {kill_t}",
            tk.first_frame_t
        )
    })?;
    expect_gate(case, &gate_text, gate_exit)?;
    judge_journey(out, &harness, &want, true)?;
    if let (Some(td), Some(seen)) = (ship.taildrop, &taildrop) {
        judge_taildrop(out, scenario, td, seen, dropped_at_kill.unwrap_or(0))?;
    }
    // The primary's device state at the promoted cut: kept by the
    // supervisor (resident standby), or the whole checkpoint PoC-A loaded
    // (stored as shipped).
    let primary_dev = if shared {
        keep_dir.join(format!("{}.dev", p.epoch))
    } else {
        p.loaded_file.clone()
    };
    if production {
        // No vmdesc was asked for, so no device compare; the standby
        // QEMU says it loaded such a stream.
        let stderr = read(out, &format!("vm-{STANDBY}/qemu.stderr"))?;
        ensure(stderr.contains(NO_VMDESC), || {
            format!(
                "the standby QEMU did not load a stream without vmdesc (no '{NO_VMDESC}'):\n{stderr}"
            )
        })?;
    } else {
        promoted_dev_check(
            out,
            scenario,
            &primary_dev,
            p.resave.as_deref(),
            match mode {
                Mode::DevField => DevWant::Alone(crate::supervisor::DEV_FIELD),
                Mode::DropVq => DevWant::Among(DROP_VQ_FIELD),
                _ => DevWant::Equal,
            },
        )?;
    }
    if let Some(pb) = &primary_blocks {
        let sb = node_blocks(&mut rig, STANDBY, &standby_ram)?;
        let report = blocks_compare(pb, &sb);
        write_new(&out.join("blocks"), &report)?;
        let differs: Vec<&str> = report
            .lines()
            .filter(|l| l.starts_with("rom-differs"))
            .collect();
        if mode == (Mode::RebootProtected { plant_rom: true }) {
            // The flipped byte is the last of the last block shipped.
            let last = pb
                .iter()
                .map(|(name, b)| format!("rom-differs {name} +{:#x} bytes 1", b.len() - 1))
                .collect::<Vec<_>>();
            ensure(
                differs.len() == 1 && last.iter().any(|l| l == differs[0]),
                || {
                    format!(
                        "planted re-shipped byte not named alone by the blocks compare:\n{report}"
                    )
                },
            )?;
            say(&format!(
                "{scenario}: the blocks compare names the byte flipped in the re-shipped blocks: {}",
                differs[0]
            ));
        } else {
            ensure(differs.is_empty(), || {
                format!("promoted non-shared blocks differ from the primary's:\n{report}")
            })?;
            say(&format!(
                "{scenario}: promoted non-shared blocks equal the primary's\n{report}"
            ));
        }
    }
    match mode {
        Mode::Reboot => reboot_promoted(&mut rig, &harness, out, 1)?,
        Mode::RebootProtected { plant_rom: false } => reboot_promoted(&mut rig, &harness, out, 2)?,
        _ => {}
    }
    if mode.detects() {
        rig_did_not_promote(out)?;
        let text = granted_before_promoted(
            &read(out, "receiver.log")?,
            &read(out, "rig.log")?,
            p.promoted,
        )?;
        say(&format!("{scenario}: {text}"));
    }
    if matches!(mode, Mode::Detect | Mode::Production { .. }) {
        // Liveness (hyp H-34384181): the checker alone would pass a slow
        // detector up to the client's reply timeout. Timed from the
        // standby's last heartbeat, the last sign of life it could see:
        // from the kill stamp it would include the rig's own link cut,
        // a spawned `tc` that lands 5 to 140 ms late on a loaded host.
        let last = detection
            .as_ref()
            .ok_or("detection run without a detection report")?
            .recv_t;
        let ms = p.promoted.saturating_sub(last) / 1_000_000;
        ensure(p.promoted >= kill_t && ms <= PROMOTED_BOUND_MS, || {
            format!(
                "last heartbeat at {last} -> promoted (RARP) at {}: {ms} ms, bound \
                 {PROMOTED_BOUND_MS} ms (kill at {kill_t})",
                p.promoted
            )
        })?;
        say(&format!(
            "{scenario}: last heartbeat -> promoted (RARP) {ms} ms, within {PROMOTED_BOUND_MS} ms; \
             kill -> promoted {} ms",
            p.promoted.saturating_sub(kill_t) / 1_000_000
        ));
    }
    if planted || ship.pipelined.is_some_and(|p| p.release_next) {
        // The plant must be caught for the right reason: the ID whose
        // reply the early release let out is the one reported missing.
        let id = format!(
            "{}:{}",
            bennu_harness::text::fmt_nonce(manifest.nonce),
            trigger.seq
        );
        let verdict = read(out, "verdict")?;
        ensure(
            verdict
                .lines()
                .any(|l| l == format!("reason missing-id {id}")),
            || format!("verdict does not name the lost ID {id}:\n{verdict}"),
        )?;
        say(&format!("{scenario}: the verdict names the lost ID {id}"));
    }
    Ok(())
}

/// The field `--plant drop-vq` shows up in: virtio-net's virtio state
/// (status and the broken subsection the standby's load sets).
const DROP_VQ_FIELD: &str = "0000:00:01.0/virtio-net/virtio";

/// Fields that may differ between the primary's device state at a cut and
/// the standby's after loading it (`acceptance/devstate.ignore`).
pub(crate) const DEVSTATE_IGNORE: &str = include_str!("../../../acceptance/devstate.ignore");

/// What the device-state compare at promotion must find.
#[derive(Debug, Clone, Copy)]
enum DevWant {
    /// No field differs (modulo the ignore list).
    Equal,
    /// Exactly this field differs (`--plant dev-field`).
    Alone(&'static str),
    /// This field differs, maybe with others (`--plant drop-vq`: the
    /// standby's load finds the queue inconsistent and marks the device
    /// broken, which also raises an interrupt).
    Among(&'static str),
}

/// Device-state equality at promotion (TASK-0047): the primary's device
/// state at the promoted cut against the standby's, saved after its load
/// and before `cont`, modulo `acceptance/devstate.ignore`. Writes
/// `devstate` (the report) and both sides as `dev-primary.json` and
/// `dev-standby.json`. What must differ is `want`.
fn promoted_dev_check(
    out: &Path,
    scenario: &str,
    primary: &Path,
    standby: Option<&Path>,
    want: DevWant,
) -> Result<()> {
    let standby =
        standby.ok_or("device-state compare: the promotion saved no device state back")?;
    let ignore = oracle::parse_ignore_list(DEVSTATE_IGNORE)?;
    let (a, b) = (oracle::dev_state(primary)?, oracle::dev_state(standby)?);
    write_new(&out.join("dev-primary.json"), &a)?;
    write_new(&out.join("dev-standby.json"), &b)?;
    let c = oracle::dev_compare(&a, &b, &ignore)?;
    let report = oracle::render_compare(&c);
    write_new(
        &out.join("devstate"),
        &format!(
            "bennu-devstate 1\nprimary {}\nstandby {}\nplant {}\n{report}",
            primary.display(),
            standby.display(),
            match want {
                DevWant::Equal => "none",
                DevWant::Alone(f) | DevWant::Among(f) => f,
            }
        ),
    )?;
    say(&format!(
        "{scenario}: device state at promotion: {}",
        report.trim_end().replace('\n', "; ")
    ));
    let named: Vec<String> = c.diffs.iter().map(|d| strip_section_id(&d.path)).collect();
    match want {
        DevWant::Equal => {}
        DevWant::Alone(f) => {
            ensure(named == [f], || {
                format!("planted {f} not named alone by the device-state compare:\n{report}")
            })?;
            say(&format!(
                "{scenario}: the device-state compare names exactly the planted field {}",
                c.diffs[0].path
            ));
            return Ok(());
        }
        DevWant::Among(f) => {
            ensure(named.iter().any(|n| n == f), || {
                format!("{f} not named by the device-state compare:\n{report}")
            })?;
            say(&format!("{scenario}: the device-state compare names {f}"));
            return Ok(());
        }
    }
    ensure(c.diffs.is_empty(), || {
        format!(
            "device state differs between the primary's cut and the promoted standby:\n{report}"
        )
    })
}

/// `serial (12)/state/scr` -> `serial/state/scr`. Pure.
fn strip_section_id(path: &str) -> String {
    match oracle::section_of(path) {
        Some(s) => format!("{}{}", oracle::section_name(s), &path[s.len()..]),
        None => path.to_string(),
    }
}

/// Bounds the promoted guest's reboot up to its server's ready line.
const REBOOT_TIMEOUT: Duration = Duration::from_secs(30);
/// Transactions of the fresh client after the reboot.
const REBOOT_TXNS: u64 = 5;

/// Reboot journey (TASK-0045), after a PASS failover: the promoted QEMU
/// is set to reset on a reboot (the rig runs QEMU with `-no-reboot`), then
/// `system_reset`. The guest must boot again (its ready line on the
/// standby's console: two boots in all, counting the primary's), so its
/// BIOS and option ROMs must be whole on the standby. A fresh client with a
/// new nonce then needs every one of its acks (the reboot emptied the
/// RAM-only store and broke the journey's connection, which was done).
/// Fails naming `no-boot-after-reset` or `qemu-exited-after-reset`.
fn reboot_promoted(rig: &mut Rig, harness: &Path, out: &Path, primary_boots: usize) -> Result<()> {
    let ready = |n: &str| -> Result<usize> {
        Ok(read(out, &format!("vm-{n}/console.log"))?
            .lines()
            .filter(|l| l.contains(crate::rig::GUEST_READY))
            .count())
    };
    let before = (ready(PRIMARY)?, ready(STANDBY)?);
    ensure(before == (primary_boots, 0), || {
        format!("boots before the reset (primary, standby): {before:?}, want ({primary_boots}, 0)")
    })?;
    rig.qmp(
        STANDBY,
        r#"{"execute": "set-action", "arguments": {"reboot": "reset"}}"#,
    )?;
    rig.qmp(STANDBY, r#"{"execute": "system_reset"}"#)
        .map_err(|e| format!("qemu-exited-after-reset: {STANDBY}: {e}"))?;
    let deadline = Instant::now() + REBOOT_TIMEOUT;
    while ready(STANDBY)? == 0 {
        if let Err(e) = rig.qmp(STANDBY, r#"{"execute": "query-status"}"#) {
            return Err(format!("qemu-exited-after-reset: {STANDBY}: {e}"));
        }
        if Instant::now() > deadline {
            let console = read(out, &format!("vm-{STANDBY}/console.log"))?;
            return Err(format!(
                "no-boot-after-reset: no '{}' on {STANDBY}'s console within {REBOOT_TIMEOUT:?}; \
                 console:\n{console}",
                crate::rig::GUEST_READY
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
    let boots = ready(PRIMARY)? + ready(STANDBY)?;
    ensure(boots == primary_boots + 1, || {
        format!("{boots} boots in all, want {}", primary_boots + 1)
    })?;
    let nonce = bennu_harness::text::fmt_nonce(crate::scenarios::fresh_nonce(harness)?);
    let log = out.join("reboot-client.log");
    let exe = harness.to_string_lossy().into_owned();
    let server = format!("{GUEST_IP}:{}", topo::GUEST_PORT_TCP);
    let (count, log_s) = (REBOOT_TXNS.to_string(), log.to_string_lossy().into_owned());
    let argv = [
        exe.as_str(),
        "client",
        "--server",
        &server,
        "--nonce",
        &nonce,
        "--count",
        &count,
        "--log",
        &log_s,
        "--interval-ms",
        "10",
        "--payload-bytes",
        "64",
        "--reply-timeout-ms",
        "5000",
    ];
    let st = rig
        .spawn_logged(CLIENT, &argv, &out.join("reboot-client.stderr"))?
        .wait()
        .map_err(|e| format!("reboot client: {e}"))?;
    let acks = trigger::scan(&fs::read_to_string(&log).unwrap_or_default())
        .acks
        .len() as u64;
    ensure(st.success() && acks == REBOOT_TXNS, || {
        format!(
            "after the reboot a fresh client got {acks} of {REBOOT_TXNS} acks ({st}): {}",
            fs::read_to_string(out.join("reboot-client.stderr")).unwrap_or_default()
        )
    })?;
    say(&format!(
        "reboot: {STANDBY} booted again after system_reset ({boots} boots in all); \
         a fresh client got {acks} of {REBOOT_TXNS} acks"
    ));
    Ok(())
}

/// TASK-0056: reboot the protected primary's guest (`set-action`
/// reboot=reset, then `system_reset`) and wait for its second ready line.
/// Then the supervisor must name a cut after the reset that shipped the
/// non-shared blocks again (`reshipped-blocks`): the reset rewrites them,
/// so without that line the reboot proved nothing. A supervisor that died
/// on a cut is named with its stderr.
fn reboot_primary(rig: &mut Rig, out: &Path, sup: &mut Supervisor) -> Result<()> {
    let ready = || -> Result<usize> {
        Ok(read(out, &format!("vm-{PRIMARY}/console.log"))?
            .lines()
            .filter(|l| l.contains(crate::rig::GUEST_READY))
            .count())
    };
    ensure(ready()? == 1, || {
        format!("{PRIMARY}: not one boot before the reset")
    })?;
    rig.qmp(
        PRIMARY,
        r#"{"execute": "set-action", "arguments": {"reboot": "reset"}}"#,
    )?;
    let t0 = Instant::now();
    rig.qmp(PRIMARY, r#"{"execute": "system_reset"}"#)?;
    while ready()? < 2 {
        if t0.elapsed() > REBOOT_TIMEOUT {
            return Err(sup.explain(format!(
                "no-boot-after-reset: no second '{}' on {PRIMARY}'s console within \
                 {REBOOT_TIMEOUT:?}",
                crate::rig::GUEST_READY
            )));
        }
        thread::sleep(Duration::from_millis(50));
    }
    let booted = t0.elapsed();
    let l = sup.wait_line("reshipped-blocks", SUPERVISOR_TIMEOUT)?;
    say(&format!(
        "reboot-protected: {PRIMARY} booted again in {} ms under protection; supervisor {l}",
        booted.as_millis()
    ));
    Ok(())
}

/// Every listed non-shared block of `node` (`acceptance/ramblocks.expected`),
/// read without migration code ([`read_block`]); `scratch` for pmemsave.
fn node_blocks(rig: &mut Rig, node: &str, scratch: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let list = oracle::parse_block_list(RAMBLOCKS_EXPECTED)?;
    let r = rig.qmp(
        node,
        r#"{"execute": "human-monitor-command", "arguments": {"command-line": "info ramblock"}}"#,
    )?;
    let info = oracle::parse_ramblocks(&qmp::hmp_text(&r)?)?;
    oracle::check_block_list(&info, SHARED_BLOCK, &list)?;
    list.iter()
        .map(|spec| {
            Ok((
                spec.name.clone(),
                read_block(rig, node, spec, &info, scratch)?,
            ))
        })
        .collect()
}

/// One line per block, primary `p` against standby `s` (same order):
/// `rom-equal <name> <len>` or `rom-differs <name> +<first> bytes <n>`. Pure.
fn blocks_compare(p: &[(String, Vec<u8>)], s: &[(String, Vec<u8>)]) -> String {
    let mut out = String::new();
    for ((name, a), (_, b)) in p.iter().zip(s) {
        let first = (a.len() != b.len())
            .then_some(a.len().min(b.len()))
            .or_else(|| a.iter().zip(b).position(|(x, y)| x != y));
        match first {
            None => out.push_str(&format!("rom-equal {name} {:#x}\n", a.len())),
            Some(off) => out.push_str(&format!(
                "rom-differs {name} +{off:#x} bytes {}\n",
                a.iter().zip(b).filter(|(x, y)| x != y).count()
            )),
        }
    }
    out
}

/// Workload of a cut-policy measurement run (`measure`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workload {
    /// No client: the guest only idles.
    Idle,
    /// The journey client's request/reply transactions.
    Txn,
    /// The same, with the guest's RAM writer on ([`WRITER`]).
    Writer,
    /// [`SILENCE_ACK`] transactions, the client silent for a while, then
    /// [`SILENCE_AFTER`] more ([`parse_silence`]).
    Silence,
    /// No client: a throughput benchmark runs in a guest of `ram_mib`
    /// ([`crate::bench`]); `word` is its `cpu` or `mem<MiB>`.
    Bench {
        bench: crate::qemu::Bench,
        ram_mib: u32,
        word: &'static str,
    },
}

impl Workload {
    pub fn word(self) -> &'static str {
        match self {
            Workload::Idle => "idle",
            Workload::Txn => "txn",
            Workload::Writer => "writer",
            Workload::Silence => "silence",
            Workload::Bench { word, .. } => word,
        }
    }
}

/// The RAM-heavy workload: one store into each page of a 4 MiB working
/// set every 10 ms (about 400 MiB/s of pages dirtied, though only 100 KiB/s
/// of stores), far faster than any cut.
pub const WRITER: crate::qemu::Writer = crate::qemu::Writer {
    pages: 1024,
    period_ms: 10,
    span: 1024,
    threads: 1,
};
/// A writer whose dirty set grows with time: 16 new pages every 10 ms
/// (about 1600 pages/s, 6.5 MB/s configured) over a 32 MiB span, so the
/// set dirtied since the last cut grows for about 5 s, then stays 8192.
pub const WALK: crate::qemu::Writer = crate::qemu::Writer {
    pages: 16,
    period_ms: 10,
    span: 8192,
    threads: 1,
};
/// The realistic writer (TASK-0087): 20 puts every 10 ms (about 2000/s)
/// into the guest's key-value store under a Zipf key popularity.
pub const KV: crate::qemu::Kv = crate::qemu::Kv {
    ops: 20,
    period_ms: 10,
};
/// Eval runs kill on this ack, so the window before the kill holds enough
/// cuts to measure (the seed's own kill point is 3 to 30 acks).
const EVAL_KILL_ACK: u64 = 150;
/// Dirty-ring entries per vCPU under the `ring` modifier: QEMU's own
/// documented example size (a full ring exits the vCPU to be reaped).
pub const DIRTY_RING: u32 = 4096;

/// TASK-0061 journeys (`poc-taildrop[-unbounded]`): the egress queue
/// bounded by tail drop. A PoC-C failover (the rig promotes; no
/// heartbeat detector, which would read the stalled standby's backlog as
/// a gap) with the kv store and a UDP stream in the guest
/// ([`TAILDROP_UDP`], as a tunnel would send). After ack
/// [`TAILDROP_STALL_ACK`] the standby's receiver is stopped for
/// [`TAILDROP_STALL`]: no ack, no release, the queue fills. The queue is
/// sampled every [`TAILDROP_SAMPLE`]; held bytes must stay at or below
/// [`TAILDROP_BOUND`] and the filter must have dropped. Then the guest's
/// TCP must recover (the client's next ack after the resume, timed) and
/// the run goes on to the kill on [`TAILDROP_KILL_ACK`]; the checker and
/// the gate oracle must say PASS (a dropped frame never leaves).
/// `-unbounded` plants a filter bound far above [`TAILDROP_BOUND`]: the
/// check must name the held bytes above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TailDrop {
    pub plant_unbounded: bool,
}

impl TailDrop {
    /// `max-held-bytes` given to the filter.
    fn filter_bound(self) -> u64 {
        if self.plant_unbounded {
            1 << 40
        } else {
            TAILDROP_BOUND
        }
    }
}

/// The bound under test: the stream fills it within a fraction of the
/// stall (the 4 MiB default would take seconds). The filter takes it as
/// `max-held-bytes`.
const TAILDROP_BOUND: u64 = 32 << 10;
/// Small datagrams (about 100-byte frames, 1000 a second): a byte bound
/// leaves slack below the bound of up to one frame, and the guest's TCP
/// segments must not fit in it, or none would ever be dropped.
const TAILDROP_UDP: crate::qemu::Udp = crate::qemu::Udp {
    count: 50,
    bytes: 60,
    period_ms: 50,
};
const TAILDROP_STALL_ACK: u64 = 15;
const TAILDROP_KILL_ACK: u64 = 40;
const TAILDROP_STALL: Duration = Duration::from_secs(2);
const TAILDROP_SAMPLE: Duration = Duration::from_millis(20);
const _: () = assert!(TAILDROP_STALL_ACK < TAILDROP_KILL_ACK);

pub fn taildrop(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let plant_unbounded = match scenario {
        "poc-taildrop" => false,
        "poc-taildrop-unbounded" => true,
        _ => return Err(format!("{scenario}: want poc-taildrop[-unbounded]")),
    };
    run_with(
        out,
        seed,
        scenario,
        scenario,
        Mode::Clean,
        Variant::C { cross_check: false },
        Ship {
            knobs: crate::qemu::Knobs {
                kv: Some(KV),
                udp: Some(TAILDROP_UDP),
                ..crate::qemu::Knobs::default()
            },
            kill_after_ack: Some(TAILDROP_KILL_ACK),
            taildrop: Some(TailDrop { plant_unbounded }),
            ..Ship::default()
        },
    )
}

/// What the stall saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailDropSeen {
    pub stopped_t: u64,
    /// The client let go (the queue full).
    pub released_t: u64,
    pub resumed_t: u64,
    pub samples: u64,
    pub max_held_bytes: u64,
    /// The filter's own bound and its drop counter after the stall.
    pub filter_bound: u64,
    pub dropped_during: u64,
}

fn set_queue_bound(rig: &mut Rig, bytes: u64) -> Result<()> {
    rig.qmp(
        PRIMARY,
        &format!(
            r#"{{"execute": "qom-set", "arguments": {{"path": "/objects/bennu-gate", "property": "max-held-bytes", "value": {bytes}}}}}"#
        ),
    )
    .map(drop)
}

fn queue_state(rig: &mut Rig) -> Result<crate::gate_io::QueueState> {
    crate::gate_io::QueueState::parse(&rig.qmp(PRIMARY, r#"{"execute": "x-bennu-queue"}"#)?)
}

/// The client holds after ack [`TAILDROP_STALL_ACK`]. Stop the receiver
/// (`recv_pid`) for [`TAILDROP_STALL`], sampling the queue; once the
/// filter drops (the queue is full) release the client, so its next
/// request's ACK and reply meet a full queue and the guest's TCP must
/// retransmit.
fn stall_standby(
    rig: &mut Rig,
    client: &mut Child,
    out: &Path,
    sched: &crate::schedule::Schedule,
    recv_pid: u32,
    release: &Path,
    td: TailDrop,
) -> Result<TailDropSeen> {
    let mut pre = sched.clone();
    pre.kill_after_ack = TAILDROP_STALL_ACK;
    wait_kill_ack(rig, client, out, &pre)?;
    let before = queue_state(rig)?;
    let (mut samples, mut max_held) = (0u64, 0u64);
    let mut released_t: Option<u64> = None;
    let (stopped_t, resumed_t) = rig.stall(
        &format!("{STANDBY}-receiver"),
        recv_pid,
        TAILDROP_STALL,
        TAILDROP_SAMPLE,
        &mut |rig| {
            let q = queue_state(rig)?;
            samples += 1;
            max_held = max_held.max(q.held_bytes);
            // Planted unbounded, nothing drops: release half way.
            let full = q.dropped_packets > before.dropped_packets
                || (td.plant_unbounded && samples * TAILDROP_SAMPLE.as_millis() as u64 >= 1000);
            if full && released_t.is_none() {
                write_new(release, "released\n")?;
                released_t = Some(now_ns());
            }
            Ok(())
        },
    )?;
    let released_t = released_t.ok_or_else(|| {
        format!(
            "taildrop void: the queue never filled during the {} ms stall",
            TAILDROP_STALL.as_millis()
        )
    })?;
    let after = queue_state(rig)?;
    ensure(after.max_held_bytes == td.filter_bound(), || {
        format!(
            "filter bound {} after the stall, set {}",
            after.max_held_bytes,
            td.filter_bound()
        )
    })?;
    Ok(TailDropSeen {
        stopped_t,
        released_t,
        resumed_t,
        samples,
        max_held_bytes: max_held,
        filter_bound: after.max_held_bytes,
        dropped_during: after.dropped_packets - before.dropped_packets,
    })
}

/// The guest's TCP segments in a gate `frames` file emitted in
/// `[since, until)` that never reached the switch: the queue dropped them
/// (a run ends with frames still held: hence the window). Pure.
fn dropped_tcp(frames: &str, since: u64, until: u64) -> u64 {
    let mut at_switch = std::collections::HashSet::new();
    let mut emitted = Vec::new();
    for l in frames.lines() {
        let mut w = l.split_whitespace();
        let (Some(t), Some(kind), Some(hash)) = (w.next(), w.next(), w.next()) else {
            continue;
        };
        match kind {
            "switch" => {
                at_switch.insert(hash);
            }
            "emit"
                if l.contains(" tcp ")
                    && t.parse::<u64>().is_ok_and(|t| t >= since && t < until) =>
            {
                emitted.push(hash)
            }
            _ => {}
        }
    }
    emitted.iter().filter(|h| !at_switch.contains(*h)).count() as u64
}

/// Frames the gate oracle saw emitted that never reached the switch in a
/// released epoch: `emitted - at-switch - held` of its verdict. Pure.
fn missing_frames(gate_verdict: &str) -> Result<u64> {
    let n = |k: &str| -> Result<u64> {
        gate_verdict
            .lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
            .ok_or_else(|| format!("gate-verdict: no '{k}'"))?
            .parse()
            .map_err(|e| format!("gate-verdict: {k}: {e}"))
    };
    let (emitted, at_switch, held) = (n("emitted")?, n("at-switch")?, n("held")?);
    emitted.checked_sub(at_switch + held).ok_or_else(|| {
        format!("gate-verdict: {at_switch} at the switch + {held} held > {emitted} emitted")
    })
}

/// The bound held (or, planted, was named as broken), the filter dropped,
/// the missing frames equal the counted drops, and the guest's TCP recovered;
/// writes `taildrop`.
fn judge_taildrop(
    out: &Path,
    scenario: &str,
    td: TailDrop,
    seen: &TailDropSeen,
    dropped_total: u64,
) -> Result<()> {
    let acks = trigger::scan(&read(out, "client.log")?).acks;
    let next = acks.iter().find(|a| a.t > seen.resumed_t).map(|a| a.t);
    let recovery_ms = next.map(|t| (t - seen.resumed_t) as f64 / 1e6);
    let missing = missing_frames(&read(out, "gate-verdict")?)?;
    let tcp_dropped = dropped_tcp(&read(out, "frames")?, seen.stopped_t, seen.resumed_t);
    let text = format!(
        "bennu-taildrop 1\nbound {TAILDROP_BOUND}\nfilter-bound {}\nstall-ms {}\nsamples {}\n\
         max-held-bytes {}\ndropped-during-stall {}\ndropped-total {dropped_total}\n\
         missing-at-switch {missing}\ntcp-segments-dropped {tcp_dropped}\nrecovery-ms {}\n\
         request-to-reply-ms {}\n",
        seen.filter_bound,
        (seen.resumed_t - seen.stopped_t) / 1_000_000,
        seen.samples,
        seen.max_held_bytes,
        seen.dropped_during,
        recovery_ms.map_or("none".to_string(), |m| format!("{m:.1}")),
        next.map_or("none".to_string(), |t| format!(
            "{:.1}",
            (t - seen.released_t) as f64 / 1e6
        )),
    );
    write_new(&out.join("taildrop"), &text)?;
    // Counts, not frames: a frame lost without being counted (or released
    // and lost) breaks the equality. Drops in an epoch still unreleased at
    // the kill would count as held, not missing, and break it the other way;
    // the queue is far from full by then.
    ensure(missing == dropped_total, || {
        format!(
            "{missing} frame(s) missing at the switch, the filter dropped {dropped_total}\n{text}"
        )
    })?;
    let over = seen.max_held_bytes > TAILDROP_BOUND;
    if td.plant_unbounded {
        ensure(over, || {
            format!("plant void: unbounded, but held bytes never passed the bound\n{text}")
        })?;
        say(&format!(
            "{scenario}: held-bytes {} above the bound {TAILDROP_BOUND}, as planted",
            seen.max_held_bytes
        ));
        return Ok(());
    }
    ensure(!over, || {
        format!(
            "held-bytes {} above the bound {TAILDROP_BOUND}\n{text}",
            seen.max_held_bytes
        )
    })?;
    // Not vacuous: the stream filled the queue to the bound.
    ensure(seen.dropped_during > 0 && seen.samples > 0, || {
        format!("taildrop void: nothing dropped during the stall\n{text}")
    })?;
    // The guest's TCP must have lost a segment, or its recovery is untested.
    ensure(tcp_dropped > 0, || {
        format!("taildrop void: no TCP segment of the guest was dropped\n{text}")
    })?;
    let ms = recovery_ms.ok_or_else(|| format!("no client ack after the resume\n{text}"))?;
    say(&format!(
        "{scenario}: held at most {} of {TAILDROP_BOUND} bytes over {} samples, dropped {} \
         packets ({tcp_dropped} TCP segments of the guest); the client's next ack {ms:.1} ms \
         after the resume",
        seen.max_held_bytes, seen.samples, seen.dropped_during
    ));
    Ok(())
}

/// `poc-c-production` ([`Mode::Production`], TASK-0083).
pub fn production(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    run_with(
        out,
        seed,
        scenario,
        scenario,
        Mode::Production { fail_fused: true },
        Variant::C { cross_check: false },
        Ship::default(),
    )
}

/// `poch-production` (PoC-H, TASK-0077): the shipping path with `xlz4`
/// pages, under the kv writer (whose pages change in part), judged as
/// `poc-c-late-hold` (TASK-0135, [`Mode::LateHold`]): killed on ack
/// [`LATE_HOLD_KILL_ACK`], well after the background cut (1 s after the
/// first) that the planted hold waits for, so the failover itself passes
/// and only the gate oracle sees the frames that left unheld.
pub fn late_hold(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    run_with(
        out,
        seed,
        scenario,
        scenario,
        Mode::LateHold,
        Variant::C { cross_check: true },
        Ship {
            kill_after_ack: Some(LATE_HOLD_KILL_ACK),
            ..Ship::default()
        },
    )
}

/// About 100 transactions fit in the unheld second at the rig's 10 ms
/// client interval; the kill must come after it.
const LATE_HOLD_KILL_ACK: u64 = 200;

/// `poc-c-production` without its plant: the standby decodes every batch
/// against its RAM file, and the promoted node must hold every
/// acknowledged ID.
pub fn poch_production(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    run_with(
        out,
        seed,
        scenario,
        "poc-c-production",
        Mode::Production { fail_fused: false },
        Variant::C { cross_check: false },
        Ship {
            knobs: crate::qemu::Knobs {
                kv: Some(KV),
                ..crate::qemu::Knobs::default()
            },
            pages: Some("xlz4"),
            ..Ship::default()
        },
    )
}

/// `pocg-inflight` and `pocg-release-next` (PoC-G, TASK-0076): the
/// shipping path with two batches in flight ([`Pipelined`]), killed on
/// ack [`POCG_KILL_ACK`], judged by their own `journey.expected` lines.
pub fn pocg(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let release_next = match scenario {
        "pocg-inflight" => false,
        "pocg-release-next" => true,
        _ => return Err(format!("{scenario}: not a PoC-G journey")),
    };
    run_with(
        out,
        seed,
        scenario,
        scenario,
        Mode::Production { fail_fused: false },
        Variant::C { cross_check: false },
        Ship {
            policy: Some("periodic"),
            kill_after_ack: Some(POCG_KILL_ACK),
            inflight: Some(2),
            pipelined: Some(Pipelined { release_next }),
            ..Ship::default()
        },
    )
}

/// `eval-<candidate>-<workload>[-<mod>]...` (TASK-0088): a production-path
/// failover ([`Mode::Production`] without the plant, judged as
/// `poc-c-production`; `pocj` and `fenced` as `pocj-isolate`) under a
/// candidate setting and a guest workload, killed on [`EVAL_KILL_ACK`];
/// writes `measure` for `bennu-rig eval-report`. Candidates: `fused` (the
/// shipping path: fused cut, no vmdesc, device-state delta, output-bg),
/// `unfused` (the same with stop, cut and cont as three commands),
/// `periodic` (fused, cut every [`PERIOD_MS`]), `pocj`, `fenced`, and
/// `zlz4`/`xlz4` (fused with those pages). Workloads: `txn` (the client
/// only), `writer` ([`WRITER`]), `kv` ([`KV`]). Modifiers: `rto5` (the
/// client's rto_min control), `zlz4`/`xlz4` (pages), a shaped
/// replication link `1g`, `1g5`, `1g20` (1 Gbit with RTT 0, 5, 20 ms;
/// [`shaped_link`]), `k<N>` (PoC-G: N batches in flight), `tau<ms>`
/// (PoC-F: pre-ship rounds with that retention) and `b<s>` (output-bg's
/// background interval in seconds), `log` (PoC-I: the
/// receiver archives each record; the run measures the log, [`crate::poci`])
/// `a<N>` (kill on ack N instead), and the scale sweep's `m<MiB>` (guest RAM),
/// `v<N>` (vCPUs) and `ring` (KVM's dirty ring, [`DIRTY_RING`]).
pub fn eval(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let ship = parse_eval(scenario)?;
    if let Some(journal) = ship.isolate {
        let opts = crate::fence::Opts {
            journal,
            case: Some("pocj-isolate"),
            knobs: ship.knobs,
            kill_after_ack: ship.kill_after_ack,
            eval: ship.eval,
            client_rto_min_ms: ship.client_rto_min_ms,
            pages: ship.pages,
            link: ship.link,
            inflight: ship.inflight,
            blip_first: false,
            live_seed: ship.live_seed,
            rejoin: None,
            reprotect: None,
            wg: ship.wg,
        };
        return crate::fence::run_with(out, seed, scenario, crate::fence::Case::Isolate, opts);
    }
    run_with(
        out,
        seed,
        scenario,
        "poc-c-production",
        Mode::Production { fail_fused: false },
        Variant::C { cross_check: false },
        ship,
    )
}

/// The eval modifier `1g<rtt ms>` (`1g`: RTT 0): netem rate 1 Gbit each
/// way and half the round trip of delay each way; `100m<rtt ms>` the
/// same at 100 Mbit (TASK-0155). Pure.
pub fn shaped_link(m: &str) -> Option<crate::schedule::Netem> {
    let (rate, rtt) = if let Some(r) = m.strip_prefix("100m") {
        (100, r)
    } else {
        (1000, m.strip_prefix("1g")?)
    };
    let rtt_ms: u64 = match rtt {
        "" => 0,
        n => n.parse().ok()?,
    };
    Some(crate::schedule::Netem {
        delay_us: rtt_ms * 1000 / 2,
        rate_mbit: Some(rate),
    })
}

/// The [`Ship`] of an eval name (see [`eval`]). Pure.
pub fn parse_eval(scenario: &str) -> Result<Ship> {
    let want = || {
        format!(
            "{scenario}: want eval-<fused|unfused|periodic|pocj|fenced|zlz4|xlz4>-<txn|writer|kv|cpu|mem<MiB>>\
             [-rto5][-zlz4|-xlz4][-clear|-1g|-1g5|-1g20|-100m][-k<N>][-tau<ms>][-b<s>][-log][-a<N>]\
             [-m<MiB>][-v<N>][-ring][-ls<N>][-wg]"
        )
    };
    let rest = scenario.strip_prefix("eval-").ok_or_else(want)?;
    let mut words = rest.split('-');
    let (candidate, workload) = (
        words.next().ok_or_else(want)?,
        words.next().ok_or_else(want)?,
    );
    // PoC-H: the shipping path (fused) with its pages encoded.
    let (candidate, mut pages) = match candidate {
        "zlz4" => ("fused", Some("zlz4")),
        "xlz4" => ("fused", Some("xlz4")),
        c => (c, None),
    };
    let (mut rto, mut link, mut inflight) = (None, None, None);
    let (mut archive, mut kill_ack) = (false, None);
    let (mut tau_ms, mut background_ms) = (None, None);
    let (mut ram_mib, mut vcpus, mut ring) = (None, None, false);
    let mut live_seed = None;
    let mut wg = false;
    for m in words {
        // TASK-0127: `ls<N>`, N live seed passes before the first cut.
        if let Some(n) = m.strip_prefix("ls") {
            let n: u8 = n.parse().ok().filter(|n| *n > 0).ok_or_else(want)?;
            if live_seed.replace(n).is_some() {
                return Err(want());
            }
            continue;
        }
        // Scale sweep: `m<MiB>` guest RAM, `v<N>` vCPUs, `ring` KVM's dirty
        // ring ([`DIRTY_RING`] entries) instead of the bitmap.
        let positive = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
        if let Some(n) = m.strip_prefix('m').and_then(positive) {
            if ram_mib.replace(n).is_some() {
                return Err(want());
            }
            continue;
        }
        if let Some(n) = m.strip_prefix('v').and_then(positive) {
            if vcpus.replace(n).is_some() {
                return Err(want());
            }
            continue;
        }
        if m == "ring" && !ring {
            ring = true;
            continue;
        }
        if let Some((t, b)) = tau_or_background(m) {
            if (t.is_some() && tau_ms.is_some()) || (b.is_some() && background_ms.is_some()) {
                return Err(want());
            }
            tau_ms = tau_ms.or(t);
            background_ms = background_ms.or(b);
            continue;
        }
        match m {
            "rto5" if rto.is_none() => rto = Some(crate::fence::RTO_MIN_CONTROL_MS),
            // TASK-0141: the replication path through WireGuard.
            "wg" if !wg => wg = true,
            "log" if !archive => archive = true,
            _ if kill_ack.is_none() && m.starts_with('a') => {
                let k: u64 = m[1..].parse().map_err(|_| want())?;
                if k == 0 {
                    return Err(want());
                }
                kill_ack = Some(k);
            }
            "zlz4" | "xlz4" if pages.is_none() => {
                pages = Some(if m == "zlz4" { "zlz4" } else { "xlz4" });
            }
            // The replication link without the schedule's drawn delay.
            "clear" if link.is_none() => link = Some(crate::schedule::Netem::default()),
            _ if link.is_none() && shaped_link(m).is_some() => link = shaped_link(m),
            _ if inflight.is_none() && m.starts_with('k') => {
                let k: u64 = m[1..].parse().map_err(|_| want())?;
                if k == 0 {
                    return Err(want());
                }
                inflight = Some(k);
            }
            _ => return Err(want()),
        }
    }
    // (label, label under the rto_min control, unfused, policy, isolate)
    type Candidate = (
        &'static str,
        &'static str,
        bool,
        Option<&'static str>,
        Option<crate::fence::Journal>,
    );
    let (label, label_rto, unfused, policy, isolate): Candidate = match candidate {
        "fused" => ("fused", "fused-rto5", false, None, None),
        "unfused" => ("unfused", "unfused-rto5", true, None, None),
        "periodic" => ("periodic", "periodic-rto5", false, Some("periodic"), None),
        "pocj" => (
            "pocj",
            "pocj-rto5",
            false,
            None,
            Some(crate::fence::Journal::On),
        ),
        "fenced" => (
            "fenced",
            "fenced-rto5",
            false,
            None,
            Some(crate::fence::Journal::Off),
        ),
        _ => return Err(want()),
    };
    let (workload, mut knobs): (&'static str, crate::qemu::Knobs) = match workload {
        "txn" => ("txn", crate::qemu::Knobs::default()),
        "writer" => (
            "writer",
            crate::qemu::Knobs {
                writer: Some(WRITER),
                ..crate::qemu::Knobs::default()
            },
        ),
        "kv" => (
            "kv",
            crate::qemu::Knobs {
                kv: Some(KV),
                ..crate::qemu::Knobs::default()
            },
        ),
        // A throughput benchmark beside the client (`bench.rs`).
        w => match crate::bench::parse_workload(w) {
            Some(b) => (
                &*w.to_string().leak(),
                crate::qemu::Knobs {
                    bench: Some(b),
                    ..crate::qemu::Knobs::default()
                },
            ),
            None => return Err(want()),
        },
    };
    // The candidate column: the fused path with pages is named by its
    // pages alone (as PoC-H's table did); PoC-G adds its K.
    let base = match (pages, rto) {
        (Some(_), Some(_)) => return Err(want()),
        (Some(p), None) if label == "fused" => p.to_string(),
        (Some(p), None) => format!("{label} {p}"),
        (None, Some(_)) => label_rto.to_string(),
        (None, None) => label.to_string(),
    };
    let mut named = match inflight {
        Some(k) => format!("{base} k{k}"),
        None => base,
    };
    if let Some(t) = tau_ms {
        named.push_str(&format!(" tau{t}"));
    }
    if let Some(b) = background_ms {
        named.push_str(&format!(" b{}", b / 1000));
    }
    if archive {
        named.push_str(" log");
    }
    let default = crate::qemu::Machine::default();
    knobs.machine = crate::qemu::Machine {
        ram_mib: ram_mib.unwrap_or(default.ram_mib),
        vcpus: vcpus.unwrap_or(default.vcpus),
        dirty_ring: ring.then_some(DIRTY_RING),
    };
    if knobs.machine != default {
        named.push_str(&format!(
            " m{} v{}",
            knobs.machine.ram_mib, knobs.machine.vcpus
        ));
    }
    if ring {
        named.push_str(" ring");
    }
    if let Some(n) = live_seed {
        named.push_str(&format!(" ls{n}"));
    }
    if wg {
        named.push_str(" wg");
    }
    if archive && isolate.is_some() {
        return Err(format!(
            "{scenario}: log runs on the shipping path only, not pocj or fenced"
        ));
    }
    Ok(Ship {
        knobs,
        unfused,
        policy,
        kill_after_ack: Some(kill_ack.unwrap_or(EVAL_KILL_ACK)),
        // One process per run: the leak is its one label.
        eval: Some((named.leak(), workload)),
        client_rto_min_ms: rto,
        isolate,
        pages,
        link,
        inflight,
        pipelined: None,
        tau_ms,
        background_ms,
        archive,
        taildrop: None,
        live_seed,
        wg,
        witness_flap: None,
    })
}

/// The PoC-F modifiers of eval and silence names: `tau<ms>` (pre-ship
/// retention) or `b<s>` (background interval), as `(tau ms, background
/// ms)`; `None` for any other word. Pure.
pub fn tau_or_background(m: &str) -> Option<(Option<u64>, Option<u64>)> {
    if let Some(t) = m.strip_prefix("tau") {
        return t.parse().ok().map(|t| (Some(t), None));
    }
    let b: u64 = m.strip_prefix('b')?.parse().ok().filter(|b| *b > 0)?;
    Some((None, Some(b * 1000)))
}

/// Silence runs: transactions before the silence (the client holds after
/// this ack) and after it (the first of them is the one measured).
pub const SILENCE_ACK: u64 = 20;
pub const SILENCE_AFTER: u64 = 5;

/// A `silence-<plain|bg>-<none|walk|set>-<T>s[-early-release|-release-ahead]`
/// scenario: the cut policy (`plain`: output; `bg`: output-bg), the guest
/// writer (none, [`WALK`], [`WRITER`]), the silence and the plant armed
/// when it starts, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Silence {
    pub policy: &'static str,
    pub writer: Option<crate::qemu::Writer>,
    pub writer_word: &'static str,
    pub silence: Duration,
    /// Armed when the silence starts: `-early-release`, `-release-ahead`.
    pub plant: Option<MeasurePlant>,
    /// `kv`: the key-value writer instead of a RAM writer.
    pub kv: Option<crate::qemu::Kv>,
    /// Modifiers: a shaped link (`-1g`...), PoC-F's retention
    /// (`-tau<ms>`), the background interval (`-b<s>`).
    pub link: Option<crate::schedule::Netem>,
    pub tau_ms: Option<u64>,
    pub background_ms: Option<u64>,
    /// `-checked`: every cut runs the page compare as a cross-check
    /// (unfused), and a changed page no batch or pre-ship carried ends
    /// the run.
    pub checked: bool,
}

impl Silence {
    /// The modifiers as `measure`'s `variant` (`-` without any).
    pub fn variant(&self) -> String {
        let mut v: Vec<String> = Vec::new();
        if let Some(l) = self.link {
            v.push(l.label().replace(' ', "_"));
        }
        if let Some(b) = self.background_ms {
            v.push(format!("b{}", b / 1000));
        }
        if let Some(t) = self.tau_ms {
            v.push(format!("tau{t}"));
        }
        if self.checked {
            v.push("checked".into());
        }
        if v.is_empty() {
            "-".into()
        } else {
            v.join(",")
        }
    }
}

/// Parse a `silence-` scenario name. Pure.
pub fn parse_silence(scenario: &str) -> Result<Silence> {
    let want = || {
        format!(
            "{scenario}: want silence-<plain|bg>-<none|walk|set|kv>-<T>s[-1g|-1g5|-1g20][-b<s>]\
             [-tau<ms>][-checked][-early-release|-release-ahead]"
        )
    };
    let rest = scenario.strip_prefix("silence-").ok_or_else(want)?;
    let (rest, plant) = if let Some(r) = rest.strip_suffix("-early-release") {
        (r, Some(MeasurePlant::EarlyRelease))
    } else if let Some(r) = rest.strip_suffix("-release-ahead") {
        (r, Some(MeasurePlant::ReleaseAhead))
    } else {
        (rest, None)
    };
    let mut f = rest.split('-');
    let (Some(p), Some(w), Some(t)) = (f.next(), f.next(), f.next()) else {
        return Err(want());
    };
    let (mut link, mut tau_ms, mut background_ms) = (None, None, None);
    let mut checked = false;
    for m in f {
        if m == "checked" && !checked {
            checked = true;
            continue;
        }
        match (shaped_link(m), tau_or_background(m)) {
            (Some(l), _) if link.is_none() => link = Some(l),
            (_, Some((Some(t), None))) if tau_ms.is_none() => tau_ms = Some(t),
            (_, Some((None, Some(b)))) if background_ms.is_none() => background_ms = Some(b),
            _ => return Err(want()),
        }
    }
    let policy = match p {
        "plain" => "output",
        "bg" => "output-bg",
        _ => return Err(want()),
    };
    let (writer, writer_word, kv) = match w {
        "none" => (None, "none", None),
        "walk" => (Some(WALK), "walk", None),
        "set" => (Some(WRITER), "set", None),
        "kv" => (None, "kv", Some(KV)),
        _ => return Err(want()),
    };
    if background_ms.is_some() && policy != "output-bg" {
        return Err(format!("{scenario}: -b<s> needs bg"));
    }
    // The client gives up a hold at HOLD_LIMIT.
    let limit = bennu_harness::client::HOLD_LIMIT;
    let secs: u64 = t
        .strip_suffix('s')
        .and_then(|s| s.parse().ok())
        .filter(|s| *s >= 1 && Duration::from_secs(*s) < limit)
        .ok_or_else(|| {
            format!("{scenario}: silence {t}: want whole seconds, 1s up to below {limit:?}")
        })?;
    Ok(Silence {
        policy,
        writer,
        writer_word,
        silence: Duration::from_secs(secs),
        plant,
        kv,
        link,
        tau_ms,
        background_ms,
        checked,
    })
}
/// Length of an idle measurement window.
const IDLE_WINDOW: Duration = Duration::from_secs(5);
/// Bounds a measurement client (at most ~160 transactions; one per epoch
/// cycle at worst).
const MEASURE_CLIENT_TIMEOUT: Duration = Duration::from_secs(120);

/// `(policy, workload, gate)` of a `measure-<policy>-<workload>[-plug|-tc]`
/// scenario name: the in-QEMU queue, or `sch_plug` driven by netlink
/// (`-plug`) or by `tc` processes (`-tc`). Pure.
pub fn parse_measure(scenario: &str) -> Result<(&'static str, Workload, GateKind)> {
    let rest = scenario
        .strip_prefix("measure-")
        .ok_or_else(|| format!("{scenario}: not a measure- scenario"))?;
    let (rest, gate) = if let Some(r) = rest.strip_suffix("-tc") {
        (r, GateKind::Tc)
    } else if let Some(r) = rest.strip_suffix("-plug") {
        (r, GateKind::Netlink)
    } else {
        (rest, default_gate(Some("cut")))
    };
    let (policy, workload) = rest
        .split_once('-')
        .ok_or_else(|| format!("{scenario}: want measure-<policy>-<workload>[-plug|-tc]"))?;
    let policy: &'static str = match policy {
        "periodic" => "periodic",
        "sense" => "sense",
        "idle" => "idle",
        "output" => "output",
        // The default policy (output-bg) has a dash of its own.
        "bg" => "output-bg",
        p => {
            return Err(format!(
                "{scenario}: policy {p}: known: periodic, sense, idle, output, bg (output-bg)"
            ));
        }
    };
    let workload = match workload {
        "idle" => Workload::Idle,
        "txn" => Workload::Txn,
        "writer" => Workload::Writer,
        w => parse_bench_workload(w).ok_or_else(|| {
            format!("{scenario}: workload {w}: known: idle, txn, writer, cpu[-m<MiB>], mem<MiB>[-m<MiB>]")
        })?,
    };
    Ok((policy, workload, gate))
}

/// `cpu` or `mem<MiB>`, then `-m<MiB>` (the guest's RAM) or nothing, as a
/// measure workload. Pure.
fn parse_bench_workload(w: &str) -> Option<Workload> {
    let mut f = w.split('-');
    let word = f.next()?;
    let bench = crate::bench::parse_workload(word)?;
    let ram_mib = match f.next() {
        None => crate::qemu::RAM_MIB,
        Some(m) => m.strip_prefix('m')?.parse().ok().filter(|n| *n > 0)?,
    };
    if f.next().is_some() {
        return None;
    }
    // One process per run: the leak is its one label.
    let word = &*w.to_string().leak();
    Some(Workload::Bench {
        bench,
        ram_mib,
        word,
    })
}

/// `measure-<policy>-<workload>[-plug|-tc]` ([`parse_measure`]): a
/// cut-policy measurement run, no failover. PoC-C batches (no
/// cross-check, so the compare does not load the host) under `--policy`,
/// behind the gate the name says. The window: idle, [`IDLE_WINDOW`] from
/// the first checkpoint; txn and writer, from the client's start to its
/// last ack. Writes `measure` (policy, workload, window, acks) next to
/// `supervisor.log`, `gate.log` and `frames`, which `bennu-rig
/// policy-report` reads. The gate oracle runs too (`gate-verdict`) and must
/// PASS (or, for a guest that emitted nothing, be vacuous): the policy must
/// not break output commit.
pub fn measure(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let (policy, workload, gate) = parse_measure(scenario)?;
    measure_run(
        out,
        seed,
        scenario,
        &Spec {
            policy,
            workload,
            gate,
            writer: (workload == Workload::Writer).then_some(WRITER),
            silence: None,
            plant: None,
            kv: None,
            link: None,
            tau_ms: None,
            background_ms: None,
            variant: "-".into(),
            checked: false,
            bench: match workload {
                Workload::Bench { bench, .. } => Some(bench),
                _ => None,
            },
            machine: crate::qemu::Machine {
                ram_mib: match workload {
                    Workload::Bench { ram_mib, .. } => ram_mib,
                    _ => crate::qemu::RAM_MIB,
                },
                ..crate::qemu::Machine::default()
            },
        },
    )
}

/// `silence-<plain|bg>-<none|walk|set>-<T>s[-early-release|-release-ahead]`
/// ([`parse_silence`]): the first reply after a silence. A
/// measurement run behind the queue, no failover: [`SILENCE_ACK`]
/// transactions, the client silent for T after the last of them (it sends
/// nothing and has acknowledged every reply, so the guest has nothing to
/// send), then [`SILENCE_AFTER`] more. `measure` adds the silence
/// (`silence-start-t`: the last ack before it; `silence-end-t`: the
/// client let go) and the writer; `bennu-rig silence-report` reduces it.
/// The gate oracle must PASS. `-early-release`: the supervisor's planted
/// early release is armed when the silence starts, so every batch cut
/// during it (background ones too) and the reply's are released without
/// being shipped. `-release-ahead`: the queue's planted release-ahead is
/// armed when the silence starts; the next release, which must be a
/// background batch's (checked), lets the client's next reply out with
/// it. With a plant the oracle must say what `acceptance/gate.expected`
/// says.
pub fn silence(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let s = parse_silence(scenario)?;
    measure_run(
        out,
        seed,
        scenario,
        &Spec {
            policy: s.policy,
            workload: Workload::Silence,
            gate: GateKind::Queue,
            writer: s.writer,
            silence: Some((s.silence, s.writer_word)),
            plant: s.plant,
            kv: s.kv,
            link: s.link,
            tau_ms: s.tau_ms,
            background_ms: s.background_ms,
            variant: s.variant(),
            checked: s.checked,
            bench: None,
            machine: crate::qemu::Machine::default(),
        },
    )
}

/// A planted bug in a measurement run; the gate oracle must then say what
/// `acceptance/gate.expected` says for the scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasurePlant {
    /// The queue holds nothing (`x-plant-passthrough`).
    Passthrough,
    /// The supervisor's early release, armed when the silence starts.
    EarlyRelease,
    /// The queue's release-ahead, armed when the silence starts: the
    /// next release, a background batch's, lets the reply out too.
    ReleaseAhead,
}

impl MeasurePlant {
    /// The supervisor's `--plant` (`None`: planted in the queue itself).
    fn supervisor_word(self) -> Option<&'static str> {
        match self {
            MeasurePlant::Passthrough => None,
            MeasurePlant::EarlyRelease => Some("early-release"),
            MeasurePlant::ReleaseAhead => Some("release-ahead"),
        }
    }
}

/// What a measurement run does.
struct Spec {
    policy: &'static str,
    workload: Workload,
    gate: GateKind,
    writer: Option<crate::qemu::Writer>,
    /// [`Workload::Silence`]: how long, and the writer's name for `measure`.
    silence: Option<(Duration, &'static str)>,
    plant: Option<MeasurePlant>,
    /// The key-value writer (silence runs).
    kv: Option<crate::qemu::Kv>,
    /// A shaped replication link, PoC-F's retention, the background
    /// interval, and their `measure` label.
    link: Option<crate::schedule::Netem>,
    tau_ms: Option<u64>,
    background_ms: Option<u64>,
    variant: String,
    /// `cut-checked` instead of `cut`.
    checked: bool,
    /// A throughput benchmark in the guest, and the machine.
    bench: Option<crate::qemu::Bench>,
    machine: crate::qemu::Machine,
}

/// `poc-e-queue-passthrough` (PoC-E): planted, the in-QEMU queue holds
/// nothing (`x-plant-passthrough`). A `measure-output-txn` run, no
/// failover: the client's transactions all complete, their replies never
/// held. The gate oracle, judging only the switch capture against the
/// standby's acks, must say what `acceptance/gate.expected` says
/// (early-frame): the queue is on the guest's output path, or its bug
/// would not show there.
pub fn queue_passthrough(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    measure_run(
        out,
        seed,
        scenario,
        &Spec {
            policy: "output",
            workload: Workload::Txn,
            gate: GateKind::Queue,
            writer: None,
            silence: None,
            plant: Some(MeasurePlant::Passthrough),
            kv: None,
            link: None,
            tau_ms: None,
            background_ms: None,
            variant: "-".into(),
            checked: false,
            bench: None,
            machine: crate::qemu::Machine::default(),
        },
    )
}

fn measure_run(out: &Path, seed: u64, scenario: &str, spec: &Spec) -> Result<()> {
    let (policy, workload, gate_kind) = (spec.policy, spec.workload, spec.gate);
    let passthrough = spec.plant == Some(MeasurePlant::Passthrough);
    let mut sched = journey_setup(out, seed, scenario, POSITIVE_REPLY_TIMEOUT_MS, HoldAt::None)?;
    if workload == Workload::Silence {
        sched.transactions = SILENCE_ACK + SILENCE_AFTER;
    }
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let tmpfs = spec.machine.tmpfs_size();
    let primary_ram = rig.mount_tmpfs_sized("primary-ram", &tmpfs)?;
    let standby_ram = rig.mount_tmpfs_sized("standby-ram", &tmpfs)?;
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    let knobs = crate::qemu::Knobs {
        writer: spec.writer,
        kv: spec.kv,
        bench: spec.bench,
        machine: spec.machine,
        ..crate::qemu::Knobs::default()
    };
    // A benchmark's work on the host clock, for the silence report.
    let _stamper = match spec.bench {
        Some(_) => Some(crate::bench::Stamper::start(
            out.join(format!("vm-{PRIMARY}")).join(crate::qemu::CONSOLE),
            out.join(crate::bench::WORK_LOG),
        )?),
        None => None,
    };
    rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&primary_file))?;
    let (install_t, emitter) = install_gate(&mut rig, gate_kind, passthrough)?;
    rig.gate_hand_over()?;
    let manifest = journey_manifest(out, &harness, &sched, &[STANDBY], None)?;
    if let Some(l) = spec.link {
        rig.shape("primary-repl", l)?;
    }
    let preship = spec.tau_ms.map(preship_arg);
    start_resident(&mut rig, out, &standby_file, knobs)?;
    let mut recv = start_receiver(&mut rig, out, &standby_ram, Some(&standby_file), &[])?;
    let mut sup = start_supervisor(
        &mut rig,
        out,
        &primary_ram,
        &SupArgs {
            ram: Some(&primary_file),
            capture: Some(if spec.checked { "cut-checked" } else { "cut" }),
            plant: spec.plant.and_then(MeasurePlant::supervisor_word),
            policy: Some(policy),
            gate: Some(gate_kind.word()),
            epochs: None,
            reference: None,
            victim: None,
            keep_dev: None,
            keep_ram: None,
            crash_point: None,
            heartbeat: false,
            fuse: true,
            frames: false,
            pages: None,
            inflight: None,
            period_ms: None,
            preship: preship.as_deref(),
            live_seed: None,
            swapped: None,
            seed_base: None,
            unprotected_after: None,
            background_ms: spec.background_ms,
        },
    )?;
    sup.wait_line("ready", SUPERVISOR_TIMEOUT)?;
    if let Workload::Bench { .. } = workload {
        thread::sleep(crate::bench::WARMUP);
    }
    let start = now_ns();
    let mut silence_lines = String::new();
    let mut planted_ahead = None;
    let (end, acks) = match workload {
        Workload::Idle => {
            thread::sleep(IDLE_WINDOW);
            (now_ns(), 0)
        }
        Workload::Bench { .. } => {
            thread::sleep(crate::bench::WINDOW);
            (now_ns(), 0)
        }
        Workload::Txn | Workload::Writer | Workload::Silence => {
            let release = out.join("client-release");
            let mut client = spawn_journey_client(
                &mut rig,
                &harness,
                out,
                &manifest,
                &sched,
                POSITIVE_REPLY_TIMEOUT_MS,
                spec.silence.map(|_| (SILENCE_ACK, release.as_path())),
            )?;
            if let Some((t, writer)) = spec.silence {
                let (quiet_t, end_t, ahead) =
                    match keep_silent(&mut client, &mut sup, out, &release, t, spec.plant) {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = client.kill();
                            return Err(sup.explain(e));
                        }
                    };
                planted_ahead = ahead;
                silence_lines = format!(
                    "silence-start-t {quiet_t}\nsilence-end-t {end_t}\nsilence-ms {}\nwriter {writer}\n\
                     transactions {}\nsilence-after-ack {SILENCE_ACK}\n",
                    t.as_millis(),
                    sched.transactions
                );
            }
            let deadline = Instant::now() + MEASURE_CLIENT_TIMEOUT;
            let st = loop {
                if let Some(st) = client.try_wait().map_err(|e| format!("client: {e}"))? {
                    break st;
                }
                if Instant::now() > deadline {
                    let _ = client.kill();
                    return Err(
                        sup.explain(format!("client not done within {MEASURE_CLIENT_TIMEOUT:?}"))
                    );
                }
                thread::sleep(Duration::from_millis(10));
            };
            let acks = trigger::scan(&read(out, "client.log")?).acks;
            ensure(
                st.success() && acks.len() as u64 == sched.transactions,
                || {
                    sup.explain(format!(
                        "client {st}: {} of {} transactions acknowledged",
                        acks.len(),
                        sched.transactions
                    ))
                },
            )?;
            (acks.last().map_or(start, |a| a.t), acks.len() as u64)
        }
    };
    sup.kill()?;
    stop_receiver(&mut recv)?;
    rig.stop_captures()?;
    let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
    let text = format!(
        "bennu-measure 1\npolicy {policy}\nworkload {}\ngate {}\nwindow-start-t {start}\n\
         window-end-t {end}\nacks {acks}\nvariant {}\n{silence_lines}",
        workload.word(),
        gate_kind.word(),
        spec.variant,
    );
    write_new(&out.join("measure"), &text)?;
    if let Some(e) = planted_ahead {
        // The plant is about a background batch's release.
        let rec = epoch_records(out)?
            .into_iter()
            .find(|r| r.epoch == e)
            .ok_or_else(|| format!("supervisor.log: no epoch {e}"))?;
        ensure(rec.trigger.as_deref() == Some("background"), || {
            format!(
                "plant void: the release-ahead fired on epoch {e}, cut by {:?}, not a background cut",
                rec.trigger
            )
        })?;
    }
    if spec.plant.is_some() {
        return expect_gate(scenario, &gate_text, gate_exit);
    }
    // An idle guest may emit nothing at all: the oracle then has nothing
    // to judge (INVALID, vacuous), which is a result, not a failure.
    let silent = matches!(workload, Workload::Idle | Workload::Bench { .. })
        && gate_text.contains("verdict INVALID")
        && gate_text.lines().any(|l| l == "emitted 0");
    ensure(gate_exit == Some(0) || silent, || {
        format!("{scenario}: the gate oracle did not pass:\n{gate_text}")
    })?;
    say(&format!(
        "{scenario}: seed {seed}: window {:.1} s, {acks} acks; gate oracle {}",
        (end - start) as f64 / 1e9,
        if silent {
            "INVALID (the guest emitted nothing)"
        } else {
            "PASS"
        }
    ));
    Ok(())
}

/// The epoch records of `supervisor.log` so far (complete lines only: the
/// supervisor may be writing one).
pub(crate) fn epoch_records(out: &Path) -> Result<Vec<EpochRecord>> {
    let text = read(out, "supervisor.log")?;
    let complete = &text[..text.rfind('\n').map_or(0, |i| i + 1)];
    complete
        .lines()
        .filter(|l| l.starts_with("epoch "))
        .map(EpochRecord::parse)
        .collect()
}

/// Wait until `supervisor.log` holds `n` background batches cut after
/// `after_t` (a logged epoch was shipped, acknowledged and released);
/// returns the epoch of the n-th. At most [`SUPERVISOR_TIMEOUT`].
fn background_after(out: &Path, after_t: u64, n: usize) -> Result<u64> {
    let deadline = Instant::now() + SUPERVISOR_TIMEOUT;
    loop {
        let bg: Vec<u64> = epoch_records(out)?
            .into_iter()
            .filter(|r| r.stop_t > after_t && r.trigger.as_deref() == Some("background"))
            .map(|r| r.epoch)
            .collect();
        if let Some(&e) = bg.get(n - 1) {
            return Ok(e);
        }
        if Instant::now() > deadline {
            return Err(format!(
                "{} of {n} background batches within {SUPERVISOR_TIMEOUT:?} of the client going quiet",
                bg.len()
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// A silence run's quiet phase: wait for the client's ack [`SILENCE_ACK`]
/// (it then holds), arm `plant` if any, keep the client silent for `t`,
/// let it go. Returns the ack's stamp (the silence starts: the guest's
/// reply has reached the client), when the client was let go, and for
/// the release-ahead the epoch whose release let the reply out. That
/// plant lets the client go once the supervisor waits for it, before `t`
/// if need be.
fn keep_silent(
    client: &mut Child,
    sup: &mut Supervisor,
    out: &Path,
    release: &Path,
    t: Duration,
    plant: Option<MeasurePlant>,
) -> Result<(u64, u64, Option<u64>)> {
    let deadline = Instant::now() + MEASURE_CLIENT_TIMEOUT;
    let log = out.join("client.log");
    let quiet_t = loop {
        // The client creates its log once it runs.
        let text = match fs::read_to_string(&log) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", log.display())),
        };
        let p = trigger::scan(&text);
        if let Some(a) = p.acks.iter().find(|a| a.seq == SILENCE_ACK) {
            break a.t;
        }
        if let Some(st) = client.try_wait().map_err(|e| format!("client: {e}"))? {
            return Err(format!("client ended ({st}) before ack {SILENCE_ACK}"));
        }
        if Instant::now() > deadline {
            return Err(format!(
                "no ack {SILENCE_ACK} within {MEASURE_CLIENT_TIMEOUT:?}"
            ));
        }
        thread::sleep(Duration::from_millis(1));
    };
    match plant {
        Some(MeasurePlant::ReleaseAhead) => {
            sup.arm("release-ahead")?;
            // The next release (the guest is silent: a background
            // batch's) waits until the reply is held in the filling epoch.
            let l = sup.wait_line("release-ahead-wait", SUPERVISOR_TIMEOUT)?;
            let end_t = now_ns();
            write_new(release, "released\n")?;
            let p = sup.wait_line("planted-release-ahead", SUPERVISOR_TIMEOUT)?;
            say(&format!("silence: supervisor {l}, client released, {p}"));
            return Ok((quiet_t, end_t, Some(stalled_epoch(&p)?)));
        }
        Some(MeasurePlant::EarlyRelease) => {
            sup.arm("early-release")?;
        }
        Some(MeasurePlant::Passthrough) | None => {}
    }
    // The silence is measured from the ack; arming took part of it.
    let until = quiet_t + u64::try_from(t.as_nanos()).map_err(|e| e.to_string())?;
    thread::sleep(Duration::from_nanos(until.saturating_sub(now_ns())));
    let end_t = now_ns();
    write_new(release, "released\n")?;
    Ok((quiet_t, end_t, None))
}

/// Expected outcome of each oracle scenario, `<scenario> <outcome>` lines.
pub(crate) const ORACLE_EXPECTED: &str = include_str!("../../../acceptance/oracle.expected");
/// `poc-c-dev-delta-base`: epochs the supervisor may cut before it stops,
/// enough for one whose grandparent's device state differs from the
/// parent's, which the plant needs.
const DEV_DELTA_EPOCHS: u64 = 12;

/// `poc-a2-oracle` / `poc-a2-drop-page`: PoC-A2 batches for a few epochs.
/// At the last cut the supervisor copies the whole RAM file (plain copy,
/// guest stopped) to a reference, then resumes and ships as on any cut a
/// failover would promote. RAM: reference vs the standby's file once that
/// batch is applied, before the standby loads anything (a load writes
/// kvmclock's page). The outcome must be the one `acceptance/oracle.expected`
/// names. Device state: a transport check only (the primary's last stream
/// vs the copy the standby keeps; nothing loads it here), then a bite on
/// real streams (a cut 200 ms later differs by named fields). Writes
/// `oracle`.
/// What an oracle run plants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OraclePlant {
    None,
    /// One page left out of the last batch (A2: drop-page; C: clear-dirty-bit).
    Page,
    /// PoC-C: one byte of the shipped BIOS not loaded on the standby.
    RomByte,
    /// Live seed: the last pass cleared in QEMU and never sent
    /// (`--plant skip-seed-pass`); every differing page must be one of it.
    SkipSeedPass,
    /// Reseed: no `x-bennu-restart` (`--plant no-restart`); every differing
    /// page must be one the new standby holds as zero (never seeded).
    NoRestart,
}

pub fn oracle(
    out: &Path,
    scenario: &str,
    variant: Variant,
    plant_kind: OraclePlant,
    pages: Option<&str>,
) -> Result<()> {
    oracle_with(
        out,
        scenario,
        scenario,
        variant,
        plant_kind,
        pages,
        crate::qemu::Knobs::default(),
        ORACLE_EPOCHS,
        None,
    )?;
    // The fork's copy split on every fused cut of the run (the seed's,
    // over 16 MiB, is copied in parallel).
    let parallel = crate::checkpoint::check_copy_threads(&epoch_records(out)?)?;
    say(&format!("{scenario}: cuts copied in parallel: {parallel}"));
    Ok(())
}

/// `poc-c-live-seed-oracle` / `poc-c-live-seed-skip-pass` (TASK-0127):
/// `poc-c-oracle` after a live seed (at most [`LIVE_SEED_PASSES`] passes), with the
/// walking writer ([`WALK`]) running through them, and the RAM compare at
/// the first cut: right after the passes, before a later batch could
/// repair what they missed. Planted: the last pass is never sent. The
/// walker writes each page once and returns to it only seconds later, so
/// the pages it wrote during the first pass are the plant's quiet victims
/// (a writer that rewrites its pages would repair them before the cut).
/// `-m<MiB>` after the clean name: that guest size, judged as the clean one.
pub fn live_seed_oracle(out: &Path, scenario: &str, skip_pass: bool) -> Result<()> {
    const CLEAN: &str = "poc-c-live-seed-oracle";
    let mut knobs = crate::qemu::Knobs {
        writer: Some(WALK),
        ..crate::qemu::Knobs::default()
    };
    if let Some(m) = scenario.strip_prefix(CLEAN).filter(|m| !m.is_empty()) {
        knobs.machine.ram_mib = m
            .strip_prefix("-m")
            .and_then(|n| n.parse().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{scenario}: want {CLEAN}[-m<MiB>]"))?;
    }
    let case = if skip_pass { scenario } else { CLEAN };
    oracle_with(
        out,
        scenario,
        case,
        Variant::C { cross_check: true },
        if skip_pass {
            OraclePlant::SkipSeedPass
        } else {
            OraclePlant::None
        },
        None,
        knobs,
        1,
        Some(LIVE_SEED_PASSES),
    )
}

/// The live seed cap of the oracle journeys: the first pass reads all of
/// RAM, later ones what the pass before let the guest dirty, until the
/// set is small or stops shrinking (TASK-0155), so the oracle and the
/// skip-pass plant judge the converging loop, not just two passes.
const LIVE_SEED_PASSES: u8 = 8;

/// `scale-oracle-m<MiB>-v<N>[-ring]` (TASK-0115): `poc-c-oracle` (cross-check
/// at every cut, full RAM compare at the last) on a guest of that size,
/// writing from every vCPU while it is cut: the kv store plus one
/// [`WRITER`] thread per vCPU, [`SCALE_ORACLE_EPOCHS`] cuts. Judged as
/// `poc-c-oracle` (equal). Multi-vCPU dirty coverage, and with `ring` the
/// dirty ring's.
pub fn scale_oracle(out: &Path, scenario: &str) -> Result<()> {
    let machine = parse_scale_oracle(scenario)?;
    let knobs = crate::qemu::Knobs {
        kv: Some(KV),
        writer: Some(crate::qemu::Writer {
            threads: machine.vcpus,
            ..WRITER
        }),
        machine,
        ..crate::qemu::Knobs::default()
    };
    oracle_with(
        out,
        scenario,
        "poc-c-oracle",
        Variant::C { cross_check: true },
        OraclePlant::None,
        None,
        knobs,
        SCALE_ORACLE_EPOCHS,
        None,
    )
}

/// Cuts of a scale oracle: each one a coverage check by the cross-check.
const SCALE_ORACLE_EPOCHS: u64 = 12;

/// The machine of a `scale-oracle-m<MiB>-v<N>[-ring]` name. Pure.
pub fn parse_scale_oracle(scenario: &str) -> Result<crate::qemu::Machine> {
    let want = || format!("{scenario}: want scale-oracle-m<MiB>-v<N>[-ring]");
    let rest = scenario.strip_prefix("scale-oracle-").ok_or_else(want)?;
    let mut w = rest.split('-');
    let num = |s: Option<&str>, p: char| {
        s.and_then(|s| s.strip_prefix(p))
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| *n > 0)
    };
    let ram_mib = num(w.next(), 'm').ok_or_else(want)?;
    let vcpus = num(w.next(), 'v').ok_or_else(want)?;
    let dirty_ring = match w.next() {
        None => None,
        Some("ring") => Some(DIRTY_RING),
        Some(_) => return Err(want()),
    };
    if w.next().is_some() {
        return Err(want());
    }
    Ok(crate::qemu::Machine {
        ram_mib,
        vcpus,
        dirty_ring,
    })
}

/// `case`: the `acceptance/oracle.expected` line that judges the run.
#[allow(clippy::too_many_arguments)]
fn oracle_with(
    out: &Path,
    scenario: &str,
    case: &str,
    variant: Variant,
    plant_kind: OraclePlant,
    pages: Option<&str>,
    knobs: crate::qemu::Knobs,
    epochs: u64,
    live_seed: Option<u8>,
) -> Result<()> {
    oracle_full(
        out, scenario, case, variant, plant_kind, pages, knobs, epochs, live_seed, false,
    )
}

/// `poc-c-reseed-oracle`, `poc-c-reseed-skip-pass`, `poc-c-reseed-no-restart`
/// (TASK-0134): the oracle on a primary QEMU that already protected another
/// standby. A first session ([`first_session`]: a supervisor, a standby
/// QEMU and a receiver, [`RESEED_FIRST_EPOCHS`] periodic cuts with the
/// walking writer running) ends; the standby QEMU, its receiver and its
/// RAM file are replaced by fresh ones; a new supervisor on the same
/// primary QEMU seeds the new standby, and the oracle compares at its
/// first cut. Clean and skip-pass: two live seed passes after
/// `x-bennu-restart`. no-restart: the planted supervisor skips the
/// restart and seeds with a stopped first cut (a seed pass is refused on
/// a QEMU that cut): the new standby lacks every page not dirtied since
/// the first session's last cut, which it holds as zero.
pub fn reseed_oracle(out: &Path, scenario: &str) -> Result<()> {
    let (plant, live_seed) = match scenario {
        "poc-c-reseed-oracle" => (OraclePlant::None, Some(LIVE_SEED_PASSES)),
        "poc-c-reseed-skip-pass" => (OraclePlant::SkipSeedPass, Some(LIVE_SEED_PASSES)),
        "poc-c-reseed-no-restart" => (OraclePlant::NoRestart, None),
        _ => return Err(format!("{scenario}: not a reseed oracle")),
    };
    let knobs = crate::qemu::Knobs {
        writer: Some(WALK),
        ..crate::qemu::Knobs::default()
    };
    oracle_full(
        out,
        scenario,
        scenario,
        Variant::C { cross_check: true },
        plant,
        None,
        knobs,
        1,
        live_seed,
        true,
    )
}

/// Cuts of the first session of a reseed oracle.
const RESEED_FIRST_EPOCHS: u64 = 3;

/// The first session of a reseed oracle, its logs in `out/first-session`:
/// a receiver on the standby QEMU already started (`standby_file`, its
/// store a subdirectory of `standby_ram`) and a supervisor protecting it
/// for [`RESEED_FIRST_EPOCHS`] cuts. Then the receiver and the standby
/// QEMU go, the RAM file is emptied, a fresh standby QEMU starts on it,
/// and the primary's queue gets a new `gate.log` for the next supervisor.
fn first_session(
    rig: &mut Rig,
    out: &Path,
    (primary_ram, primary_file): (&Path, &Path),
    (standby_ram, standby_file): (&Path, &Path),
    knobs: crate::qemu::Knobs,
) -> Result<()> {
    let first = out.join("first-session");
    let store = standby_ram.join("first-store");
    for d in [&first, &store] {
        fs::create_dir(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let mut recv = start_receiver_on(rig, &first, &store, Some(standby_file), &[], STANDBY)?;
    let mut sup = start_supervisor(
        rig,
        out,
        primary_ram,
        &SupArgs {
            ram: Some(primary_file),
            capture: Some("cut"),
            plant: None,
            policy: Some("periodic"),
            gate: Some("queue"),
            epochs: Some(RESEED_FIRST_EPOCHS),
            reference: None,
            victim: None,
            keep_dev: None,
            keep_ram: None,
            crash_point: None,
            heartbeat: false,
            fuse: true,
            frames: false,
            pages: None,
            inflight: None,
            period_ms: None,
            preship: None,
            live_seed: Some(LIVE_SEED_PASSES),
            swapped: None,
            seed_base: None,
            unprotected_after: None,
            background_ms: None,
        },
    )?;
    let done = sup.wait_line("done", SUPERVISOR_TIMEOUT)?;
    let st = sup.end()?;
    // queue.log only with --waterlevel yes.
    for f in ["supervisor.log", "supervisor.stderr", "queue.log"] {
        if f == "queue.log" && !out.join(f).exists() {
            continue;
        }
        fs::rename(out.join(f), first.join(f)).map_err(|e| format!("{f}: {e}"))?;
    }
    stop_receiver(&mut recv)?;
    rig.remove_guest(STANDBY)?;
    // A fresh file: all zero (sparse), the guest's size.
    fs::File::create(standby_file)
        .and_then(|f| f.set_len(knobs.machine.ram_bytes()))
        .map_err(|e| format!("{}: {e}", standby_file.display()))?;
    rig.restart_incoming(STANDBY, GUEST_IP, GUEST_MAC, knobs, standby_file)?;
    rig.qmp(STANDBY, crate::supervisor::X_IGNORE_SHARED)?;
    rig.qmp(STANDBY, ANNOUNCE_OFF)?;
    rig.gate_queue_log(PRIMARY, &out.join("gate.log"))?;
    rig.gate_hand_over()?;
    say(&format!(
        "first session: supervisor {done} ({st}); standby QEMU, receiver and RAM file replaced"
    ));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn oracle_full(
    out: &Path,
    scenario: &str,
    case: &str,
    variant: Variant,
    plant_kind: OraclePlant,
    pages: Option<&str>,
    knobs: crate::qemu::Knobs,
    epochs: u64,
    live_seed: Option<u8>,
    reseed: bool,
) -> Result<()> {
    let planted = plant_kind == OraclePlant::Page;
    let skip_pass = plant_kind == OraclePlant::SkipSeedPass;
    let no_restart = plant_kind == OraclePlant::NoRestart;
    let fork = matches!(variant, Variant::C { .. } | Variant::D { .. });
    // The planted bug and the stdout line naming its page.
    let (plant, plant_word) = match fork {
        _ if skip_pass => ("skip-seed-pass", "planted-skip-seed-pass"),
        _ if no_restart => ("no-restart", "planted-no-restart"),
        true => ("clear-dirty-bit", "planted-clear"),
        false => ("drop-page", "dropped-page"),
    };
    let want = oracle_case(ORACLE_EXPECTED, case)?;
    let mut rig = Rig::build(out)?;
    let ram_tmpfs = knobs.machine.tmpfs_size();
    let primary_ram = rig.mount_tmpfs_sized("primary-ram", &ram_tmpfs)?;
    let standby_ram = rig.mount_tmpfs_sized("standby-ram", &ram_tmpfs)?;
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    let reference = primary_ram.join("reference.ram");
    rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&primary_file))?;
    if reseed {
        rig.set_gate_log(&out.join("first-session-gate.log"));
    }
    install_gate(&mut rig, variant.gate(), false)?;
    rig.gate_hand_over()?;
    start_resident(&mut rig, out, &standby_file, knobs)?;
    if reseed {
        first_session(
            &mut rig,
            out,
            (&primary_ram, &primary_file),
            (&standby_ram, &standby_file),
            knobs,
        )?;
    }
    let mut recv = start_receiver(&mut rig, out, &standby_ram, Some(&standby_file), &[])?;
    let mut sup = start_supervisor(
        &mut rig,
        out,
        &primary_ram,
        &SupArgs {
            ram: Some(&primary_file),
            capture: variant.capture(),
            plant: (planted || skip_pass || no_restart).then_some(plant),
            // A fixed epoch count, and no client: the guest emits nothing.
            policy: Some("periodic"),
            gate: Some(variant.gate().word()),
            epochs: Some(epochs),
            reference: Some(&reference),
            victim: None,
            keep_dev: None,
            keep_ram: None,
            crash_point: None,
            heartbeat: false,
            fuse: true,
            frames: false,
            pages,
            inflight: None,
            period_ms: None,
            preship: None,
            live_seed,
            swapped: None,
            seed_base: None,
            unprotected_after: None,
            background_ms: None,
        },
    )?;
    let skipped_line = if skip_pass {
        Some(sup.wait_line(plant_word, SUPERVISOR_TIMEOUT)?)
    } else {
        None
    };
    if no_restart {
        sup.wait_line(plant_word, SUPERVISOR_TIMEOUT)?;
    }
    let dropped = if planted {
        let l = sup.wait_line(plant_word, SUPERVISOR_TIMEOUT)?;
        Some(l.rsplit(' ').next().unwrap_or_default().to_string())
    } else {
        None
    };
    // PoC-C cross-check: the supervisor names each changed page the batch
    // lacks (after shipping it); outside the plant a miss ends it.
    let missed = if fork && (planted || skip_pass || no_restart) {
        let l = sup.wait_line("missed-page", SUPERVISOR_TIMEOUT)?;
        Some(l.rsplit(' ').next().unwrap_or_default().to_string())
    } else {
        None
    };
    // The seed cut reads all RAM (zero pages skipped) and, with the
    // cross-check, every cut compares all of it: allow for big guests.
    let ram_gib = u64::from(knobs.machine.ram_mib.div_ceil(1024));
    let done = sup.wait_line(
        "done",
        SUPERVISOR_TIMEOUT + Duration::from_secs(15 * ram_gib),
    )?;
    // An ack means committed; the apply follows. Killing the receiver
    // before it left part of the last batch unapplied (found with a
    // writing guest, whose last batch is large).
    let last: u64 = done
        .rsplit(' ')
        .next()
        .and_then(|e| e.parse().ok())
        .ok_or_else(|| format!("supervisor: '{done}' names no epoch"))?;
    wait_applied(out, last)?;
    stop_receiver(&mut recv)?;
    let ram_diff = oracle::ram_diff_files(&reference, &standby_file)?;
    // Failure artifacts: the tmpfs goes with the run. Small guests only.
    if !ram_diff.is_empty() && knobs.machine.ram_mib <= crate::qemu::RAM_MIB * 4 {
        let keep = out.join("ram-differs");
        fs::create_dir(&keep).map_err(|e| format!("{}: {e}", keep.display()))?;
        for (from, name) in [
            (&reference, "reference.ram"),
            (&standby_file, "standby.ram"),
            (&primary_file, "primary-now.ram"),
        ] {
            fs::copy(from, keep.join(name)).map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }
    let ram_report = oracle::render_ram(&ram_diff, 20);
    // The standby's kept device state (redo also re-applies the pages:
    // idempotent, and the RAM was compared already).
    let (epoch, kept) = receiver::redo_latest(&standby_ram, &standby_file)?;
    let primary_dev = if fork {
        reference.with_extension("dev")
    } else {
        primary_ram.join(DEVSTATE)
    };
    let primary_state = oracle::dev_state(&primary_dev)?;
    let dev_same = oracle::dev_diff(&primary_state, &oracle::dev_state(&kept)?)?;
    // PoC-C: the non-shared blocks the seed shipped, loaded as at promotion.
    // Not with no-restart: its standby lacks most of RAM, and loading the
    // device state on it can kill QEMU (virtio rings read from zero pages).
    let roms = if fork && !no_restart {
        Some(rom_oracle(
            &mut rig,
            &standby_ram,
            &primary_ram,
            (epoch, &kept),
            plant_kind == OraclePlant::RomByte,
        )?)
    } else {
        None
    };
    // Bite on real streams: the guest runs again; cut from the rig's own
    // monitor, the same way the supervisor did, and compare.
    let later = primary_ram.join("devstate-later");
    thread::sleep(Duration::from_millis(200));
    rig.qmp(PRIMARY, r#"{"execute": "stop"}"#)?;
    if fork {
        later_fork_cut(&mut rig, &primary_ram.join("cut-later"), &later)?;
    } else {
        device_save(&mut rig, PRIMARY, &later)?;
    }
    let dev_later = oracle::dev_diff(&primary_state, &oracle::dev_state(&later)?)?;
    // Not vacuous: the device state parsed to fields, and the batches after
    // the seed carried pages (equal RAM could also mean nothing moved).
    let fields = oracle::flatten(&primary_state)?.len();
    let later_pages: u64 = read(out, "supervisor.log")?
        .lines()
        .filter(|l| l.starts_with("epoch "))
        .map(EpochRecord::parse)
        .collect::<Result<Vec<_>>>()?
        .iter()
        // A live seed's first cut carries only what the passes left.
        .skip(if live_seed.is_some() || reseed { 0 } else { 1 })
        .filter_map(|r| r.pages)
        .sum();
    let ram = match &skipped_line {
        None if no_restart => {
            unseeded_outcome(&ram_diff, &standby_file, knobs.machine.ram_bytes())?
        }
        Some(_) => skipped_outcome(
            &ram_diff,
            &read_index(&primary_ram.join("cut.skipped"))?,
            knobs.machine.ram_bytes(),
        ),
        None => ram_outcome(&ram_diff, dropped.as_deref()),
    };
    let outcome = match (ram, &roms) {
        (ram, Some((rom, _))) if ram == "equal" => rom.clone(),
        (ram, _) => ram,
    };
    let text = format!(
        "bennu-oracle 1\nsupervisor {done}\nbatch-epoch {epoch}\ndropped-page {}\nskipped-pass {}\ncross-check-missed {}\n\
         device-fields {fields}\npages-after-seed {later_pages}\noutcome {outcome}\n\
         # RAM at the last cut (reference copy) vs the standby's RAM file\n{ram_report}\
         # transport: primary device state vs the copy the standby keeps\n{}\
         # same cut vs a cut 200 ms of guest time later (must differ)\n{}\
         # non-shared RAM blocks, primary vs standby after loading the shipped ones\n{}",
        dropped.as_deref().unwrap_or("none"),
        skipped_line.as_deref().unwrap_or("none"),
        missed.as_deref().unwrap_or("none"),
        oracle::render_dev(&dev_same),
        oracle::render_dev(&dev_later),
        roms.as_ref()
            .map_or("not checked (stock QEMU ships them in its stream)\n", |r| r
                .1
                .as_str()),
    );
    write_new(&out.join("oracle"), &text)?;
    say(&format!(
        "{scenario}: {}",
        ram_report.trim_end().replace('\n', "; ")
    ));
    if fork && planted {
        // The cross-check must name the very page whose bit was dropped.
        ensure(missed.is_some() && missed == dropped, || {
            format!("cross-check named {missed:?}, the plant cleared {dropped:?}\n{text}")
        })?;
        say(&format!(
            "{scenario}: the cross-check names the page whose dirty bit was cleared: {}",
            missed.as_deref().unwrap_or_default()
        ));
    }
    ensure(fields > 0 && later_pages > 0, || {
        format!(
            "oracle vacuous: {fields} device fields, {later_pages} pages after the seed\n{text}"
        )
    })?;
    ensure(dev_same.is_empty(), || {
        format!("device state differs from the standby's copy at the same cut:\n{text}")
    })?;
    ensure(!dev_later.is_empty(), || {
        format!("oracle blind: device state of two different cuts compares equal\n{text}")
    })?;
    say(&format!(
        "{scenario}: {fields} device fields; a later cut differs in {}, e.g. {}",
        dev_later.len(),
        dev_later[0].path
    ));
    ensure(outcome == want, || {
        format!("oracle outcome '{outcome}', acceptance/oracle.expected wants '{want}':\n{text}")
    })?;
    say(&format!(
        "{scenario}: outcome {outcome}, as acceptance/oracle.expected wants"
    ));
    Ok(())
}

/// A delta against a base the standby does not hold, which the standby
/// must refuse by a CRC of what it rebuilds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrongBase {
    /// `poc-c-dev-delta-base`: the device state against the grandparent's.
    DevState,
    /// `poch-xor-base` (TASK-0098): an `xlz4` page against an older
    /// version than the standby holds.
    XorPage,
}

/// `poc-c-dev-delta-base` / `poch-xor-base` (acceptance/oracle.expected):
/// PoC-C batches, the supervisor's planted delta against a base the
/// standby does not hold, from the first cut where that base differs
/// (`planted-dev-delta-base <E>` / `planted-xor-base <gpa> epoch <E>`).
/// The standby must refuse batch E by the CRC-32C of the whole device
/// state, or of the raw batch, naming E (and its parent), and end:
/// outcome `refused-dev-state` / `refused-pages`. Writes `oracle`.
pub fn wrong_base(out: &Path, scenario: &str, variant: Variant, kind: WrongBase) -> Result<()> {
    let (plant, plant_word, pages) = match kind {
        WrongBase::DevState => ("dev-delta-base", "planted-dev-delta-base", None),
        WrongBase::XorPage => ("xor-base", "planted-xor-base", Some("xlz4")),
    };
    let want = oracle_case(ORACLE_EXPECTED, scenario)?;
    let mut rig = Rig::build(out)?;
    let primary_ram = rig.mount_tmpfs("primary-ram")?;
    let standby_ram = rig.mount_tmpfs("standby-ram")?;
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    rig.boot_vm(
        PRIMARY,
        GUEST_IP,
        GUEST_MAC,
        crate::qemu::Knobs::default(),
        Some(&primary_file),
    )?;
    install_gate(&mut rig, variant.gate(), false)?;
    rig.gate_hand_over()?;
    start_resident(&mut rig, out, &standby_file, crate::qemu::Knobs::default())?;
    let mut recv = start_receiver(&mut rig, out, &standby_ram, Some(&standby_file), &[])?;
    let mut sup = start_supervisor(
        &mut rig,
        out,
        &primary_ram,
        &SupArgs {
            ram: Some(&primary_file),
            capture: variant.capture(),
            plant: Some(plant),
            // No client: periodic cuts a quiet guest.
            policy: Some("periodic"),
            gate: Some(variant.gate().word()),
            epochs: Some(DEV_DELTA_EPOCHS),
            reference: None,
            victim: None,
            keep_dev: None,
            keep_ram: None,
            crash_point: None,
            heartbeat: false,
            fuse: true,
            frames: false,
            pages,
            inflight: None,
            period_ms: None,
            preship: None,
            live_seed: None,
            swapped: None,
            seed_base: None,
            unprotected_after: None,
            background_ms: None,
        },
    )?;
    let planted = sup.wait_line(plant_word, SUPERVISOR_TIMEOUT)?;
    let epoch: u64 = planted
        .rsplit(' ')
        .next()
        .and_then(|e| e.parse().ok())
        .ok_or_else(|| format!("supervisor: no epoch in '{planted}'"))?;
    let deadline = Instant::now() + SUPERVISOR_TIMEOUT;
    let status = loop {
        if let Some(st) = recv.try_wait().map_err(|e| format!("receiver: {e}"))? {
            break st;
        }
        if Instant::now() > deadline {
            stop_receiver(&mut recv)?;
            return Err(format!(
                "{scenario}: the receiver took batch {epoch} with a wrong delta base and went on"
            ));
        }
        thread::sleep(POLL);
    };
    // A supervisor that failed closes its socket (receiver EOF) before it
    // prints why: give it a moment, or `end` kills it with the reason unsaid.
    // Still running after that is not an error; `end` says "killed".
    let _still_running = sup.wait_exit(Duration::from_secs(2)).is_err();
    let sup_end = sup.end()?;
    let err = read(out, "receiver.stderr")?;
    let (named, refused) = match kind {
        WrongBase::DevState => (
            format!(
                "batch {epoch}: device state (xor, against parent {})",
                epoch - 1
            ),
            "refused-dev-state",
        ),
        WrongBase::XorPage => (
            format!("batch {epoch}: pages decoded (xlz4) against parent"),
            "refused-pages",
        ),
    };
    // Refused before its ack: the standby never committed E.
    let committed = read(out, "receiver.log")?.lines().any(|l| {
        l.split(' ').nth(1) == Some("committed") && l.split(' ').nth(2) == Some(&epoch.to_string())
    });
    let outcome =
        if !status.success() && err.contains(&named) && err.contains("crc32c") && !committed {
            refused.to_string()
        } else {
            format!("not-refused-{epoch}")
        };
    let text = format!(
        "bennu-oracle 1\nplanted-epoch {epoch}\nreceiver {status}: {}\nsupervisor {sup_end}\n\
         outcome {outcome}\n",
        err.trim_end().replace('\n', "; ")
    );
    write_new(&out.join("oracle"), &text)?;
    ensure(outcome == want, || {
        format!("oracle outcome '{outcome}', acceptance/oracle.expected wants '{want}':\n{text}")
    })?;
    say(&format!(
        "{scenario}: the standby refused batch {epoch}: {}",
        err.lines().last().unwrap_or_default()
    ));
    say(&format!(
        "{scenario}: outcome {outcome}, as acceptance/oracle.expected wants"
    ));
    Ok(())
}

/// What a dirty-tracking run (`tracking`) provokes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tracking {
    /// The cut of the epoch that wrote the marker page fails in QEMU right
    /// after the bitmap was cleared (`--plant fail-after-clear`); the
    /// supervisor retries it with the guest still stopped.
    FailAfterClear,
    /// After the seed the rig runs a stock `migrate` on the primary, which
    /// must be refused while x-bennu-cut tracks dirty pages.
    MigrateRefused,
}

/// Cuts of a tracking run before the supervisor stops: the marker is
/// written about the third, so several later batches follow (and would
/// repair a tear in any page the guest writes again).
const TRACKING_EPOCHS: u64 = 10;
/// Bounds one ID query of a tracking run (the last one can be left held
/// in the gate when the supervisor stops).
const TRACKING_QUERY_MS: u64 = 3000;
/// Queries before a tracking run gives up waiting for `done`.
const TRACKING_QUERIES: usize = 20;

/// `poc-c-fail-after-clear`, `poc-c-migrate-refused` (TASK-0046): PoC-C
/// batches, cross-check on, cut on output (`--policy output`, so the stall
/// watchdog runs). The guest has a marker page (`bennu_marker=1`) it
/// writes only on the first connection it accepts; the rig finds it in the
/// RAM file and hands its address to the supervisor (`--victim`). Output
/// comes from ID queries the rig sends until the supervisor is done; the
/// first one writes the marker. At the last cut the RAM is copied to a
/// reference (as `oracle`). Judged: the plant fired or the migrate was
/// refused; a batch carried the marker (for the plant, the batch of the
/// failed epoch); the cross-check missed nothing; no stalled epoch; the
/// RAM outcome `acceptance/oracle.expected` names; the gate oracle as
/// `acceptance/gate.expected` says. Writes `oracle`.
pub fn tracking(out: &Path, scenario: &str, case: Tracking) -> Result<()> {
    let want = oracle_case(ORACLE_EXPECTED, scenario)?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let primary_ram = rig.mount_tmpfs("primary-ram")?;
    let standby_ram = rig.mount_tmpfs("standby-ram")?;
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    let reference = primary_ram.join("reference.ram");
    let knobs = crate::qemu::Knobs {
        marker: true,
        ..crate::qemu::Knobs::default()
    };
    rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&primary_file))?;
    let gate_kind = default_gate(Some("cut-checked"));
    let (install_t, emitter) = install_gate(&mut rig, gate_kind, false)?;
    rig.gate_hand_over()?;
    let ram = fs::read(&primary_file).map_err(|e| format!("{}: {e}", primary_file.display()))?;
    let victim = match bennu_wire::marker::find(&ram, bennu_wire::marker::BOOT)[..] {
        [off] => oracle::gpa(off, ram.len() as u64)?,
        ref found => {
            return Err(format!(
                "want one marker page in the guest's RAM after boot, found {}",
                found.len()
            ));
        }
    };
    drop(ram);
    say(&format!("{scenario}: marker page at {victim:#x}"));
    start_resident(&mut rig, out, &standby_file, knobs)?;
    let mut recv = start_receiver(&mut rig, out, &standby_ram, Some(&standby_file), &[])?;
    let mut sup = start_supervisor(
        &mut rig,
        out,
        &primary_ram,
        &SupArgs {
            ram: Some(&primary_file),
            capture: Some("cut-checked"),
            plant: (case == Tracking::FailAfterClear).then_some("fail-after-clear"),
            policy: Some("output"),
            gate: Some(gate_kind.word()),
            epochs: Some(TRACKING_EPOCHS),
            reference: Some(&reference),
            victim: Some(victim),
            keep_dev: None,
            keep_ram: None,
            crash_point: None,
            heartbeat: false,
            fuse: true,
            frames: false,
            pages: None,
            inflight: None,
            period_ms: None,
            preship: None,
            live_seed: None,
            swapped: None,
            seed_base: None,
            unprotected_after: None,
            background_ms: None,
        },
    )?;
    sup.wait_line("ready", SUPERVISOR_TIMEOUT)?;
    let refusal = if case == Tracking::MigrateRefused {
        Some(stock_migrate(&mut rig, &primary_ram.join("stock-migrate"))?)
    } else {
        None
    };
    let mut lines = Vec::new();
    for i in 0.. {
        if i == TRACKING_QUERIES {
            return Err(sup.explain(format!(
                "supervisor not done after {i} queries: {}",
                lines.join("; ")
            )));
        }
        query_node_to(
            &mut rig,
            &harness,
            &out.join(format!("query-{i}")),
            PRIMARY,
            Some(TRACKING_QUERY_MS),
        )?;
        lines.extend(sup.drain());
        if lines.iter().any(|l| l.starts_with("done ")) {
            break;
        }
        if let Some(st) = sup.child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!(
                "supervisor exited {st} before done: {}\n{}",
                lines.join("; "),
                fs::read_to_string(&sup.stderr).unwrap_or_default()
            ));
        }
    }
    let st = sup.wait_exit(SUPERVISOR_TIMEOUT)?;
    // Every ack came before the supervisor exited: the newest committed
    // batch is the last; let its apply finish (see `wait_applied`).
    let last = read(out, "receiver.log")?
        .lines()
        .filter_map(|l| {
            l.split(" committed ")
                .nth(1)?
                .split(' ')
                .next()?
                .parse::<u64>()
                .ok()
        })
        .max()
        .ok_or("receiver.log: nothing committed")?;
    wait_applied(out, last)?;
    stop_receiver(&mut recv)?;
    rig.stop_captures()?;
    let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
    let report = TrackReport::parse(&lines);
    let read_ram = |p: &Path| fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let ram_diff = oracle::ram_diff(&read_ram(&reference)?, &read_ram(&standby_file)?)?;
    let ram_report = oracle::render_ram(&ram_diff, 20);
    let (epoch, kept) = receiver::redo_latest(&standby_ram, &standby_file)?;
    let primary_state = oracle::dev_state(&reference.with_extension("dev"))?;
    let dev_same = oracle::dev_diff(&primary_state, &oracle::dev_state(&kept)?)?;
    let outcome = ram_outcome(&ram_diff, None);
    let opt = |v: Option<u64>| v.map_or("none".to_string(), |e| e.to_string());
    let text = format!(
        "bennu-oracle 1\nsupervisor {st}\nbatch-epoch {epoch}\nvictim {victim:#x}\n\
         planted-fail {}\nmigrate {}\nvictim-shipped {}\ncross-check-missed {}\n\
         stalled {}\noutcome {outcome}\n\
         # RAM at the last cut (reference copy) vs the standby's RAM file\n{ram_report}\
         # transport: primary device state vs the copy the standby keeps\n{}",
        opt(report.planted_fail),
        refusal.as_deref().unwrap_or("not run"),
        report
            .victim_shipped
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(" "),
        if report.missed.is_empty() {
            "none".to_string()
        } else {
            report.missed.join(" ")
        },
        report.stalled.as_deref().unwrap_or("none"),
        oracle::render_dev(&dev_same),
    );
    write_new(&out.join("oracle"), &text)?;
    say(&format!(
        "{scenario}: {}",
        text.lines().skip(1).take(9).collect::<Vec<_>>().join("; ")
    ));
    match case {
        Tracking::FailAfterClear => {
            let e = report
                .planted_fail
                .ok_or_else(|| format!("plant void: no planted-fail line\n{text}"))?;
            ensure(e + 2 <= TRACKING_EPOCHS, || {
                format!("plant fired at epoch {e}: too late for later batches\n{text}")
            })?;
            ensure(report.victim_shipped.contains(&e), || {
                format!(
                    "the batch of the failed epoch {e} lacks the marker page {victim:#x}\n{text}"
                )
            })?;
        }
        Tracking::MigrateRefused => {
            let r = refusal.as_deref().unwrap_or_default();
            ensure(
                r.starts_with("refused") && r.contains(BENNU_BLOCKER),
                || format!("stock migrate not refused with '{BENNU_BLOCKER}'\n{text}"),
            )?;
            ensure(!report.victim_shipped.is_empty(), || {
                format!("no batch carried the marker page written after the refusal\n{text}")
            })?;
        }
    }
    ensure(report.missed.is_empty(), || {
        format!("the cross-check reported missed pages\n{text}")
    })?;
    ensure(report.stalled.is_none() && st.success(), || {
        format!(
            "supervisor {st}, stall watchdog: {:?}\n{text}",
            report.stalled
        )
    })?;
    ensure(dev_same.is_empty(), || {
        format!("device state differs from the standby's copy at the same cut:\n{text}")
    })?;
    expect_gate(scenario, &gate_text, gate_exit)?;
    ensure(outcome == want, || {
        format!("oracle outcome '{outcome}', acceptance/oracle.expected wants '{want}':\n{text}")
    })?;
    say(&format!(
        "{scenario}: outcome {outcome}, gate {}, as acceptance/ wants",
        gate_text
            .lines()
            .find_map(|l| l.strip_prefix("verdict "))
            .unwrap_or("none")
    ));
    Ok(())
}

/// The fork's refusal of a stock migrate while x-bennu-cut tracks pages
/// (its migration blocker); `poc-c-migrate-refused` requires it verbatim.
const BENNU_BLOCKER: &str = "x-bennu-cut tracks dirty pages";

/// Stock `migrate` of the primary to `file` (device state only: the
/// shared RAM is ignored), from the rig's own monitor. Returns `refused
/// <error>`, or, when QEMU took it, `accepted` once it completed and the
/// guest runs again (the run then goes on, so the cross-check can show
/// what an accepted migrate did to the tracking).
fn stock_migrate(rig: &mut Rig, file: &Path) -> Result<String> {
    let cmd = format!(
        r#"{{"execute": "migrate", "arguments": {{"uri": "file:{}"}}}}"#,
        file.display()
    );
    if let Err(e) = rig.qmp(PRIMARY, &cmd) {
        say(&format!("stock migrate refused: {e}"));
        return Ok(format!("refused {e}"));
    }
    say("stock migrate ACCEPTED");
    let deadline = Instant::now() + LOAD_TIMEOUT;
    loop {
        let s = rig.qmp(PRIMARY, r#"{"execute": "query-status"}"#)?;
        match qmp::field(&s, "status")? {
            "postmigrate" => break,
            _ if Instant::now() > deadline => return Err(format!("stock migrate: {s}")),
            _ => thread::sleep(POLL),
        }
    }
    rig.qmp(PRIMARY, r#"{"execute": "cont"}"#)?;
    Ok("accepted".into())
}

/// What a tracking run's supervisor said on stdout. Pure.
#[derive(Debug, Default, PartialEq, Eq)]
struct TrackReport {
    planted_fail: Option<u64>,
    victim_shipped: Vec<u64>,
    /// `missed-page` addresses, in order.
    missed: Vec<String>,
    stalled: Option<String>,
}

impl TrackReport {
    fn parse(lines: &[String]) -> TrackReport {
        let mut r = TrackReport::default();
        for l in lines {
            let (word, rest) = l.split_once(' ').unwrap_or((l, ""));
            match word {
                "planted-fail" => r.planted_fail = rest.parse().ok(),
                "victim-shipped" => r.victim_shipped.extend(rest.parse::<u64>().ok()),
                "missed-page" => r.missed.push(rest.to_string()),
                "stalled-epoch" => r.stalled = Some(rest.to_string()),
                _ => {}
            }
        }
        r
    }
}

/// The non-shared RAM blocks of the reference machine, how the oracle
/// reads each (`acceptance/ramblocks.expected`).
const RAMBLOCKS_EXPECTED: &str = include_str!("../../../acceptance/ramblocks.expected");
/// The shared RAM block: the `memory-backend-file` guest RAM lives in.
const SHARED_BLOCK: &str = "ram0";
/// The block `poc-c-drop-rom-byte` plants in: the BIOS the guest resets into.
const PLANT_BLOCK: &str = "pc.bios";

/// PoC-C full-state oracle, non-shared RAM blocks (TASK-0045): the
/// primary's blocks must be exactly the listed ones; the standby loads the
/// seed's blocks section (`x-bennu-load-blocks`) and then the kept device
/// state `dev`, as at promotion but without `cont`; then each block is
/// read on both nodes through its listed path and compared.
/// `plant` (drop-rom-byte): before the load, the first byte of
/// [`PLANT_BLOCK`] whose shipped value differs from the standby's own
/// is set back to the standby's value, as if it were never shipped; no
/// such byte is a void plant. Returns the outcome (`equal`,
/// `names-dropped-rom-byte` when exactly the planted byte differs, else
/// `rom-differs-<n>`) and a report.
fn rom_oracle(
    rig: &mut Rig,
    store: &Path,
    scratch: &Path,
    dev: (u64, &Path),
    plant: bool,
) -> Result<(String, String)> {
    let list = oracle::parse_block_list(RAMBLOCKS_EXPECTED)?;
    let info = |rig: &mut Rig, node: &str| -> Result<Vec<oracle::RamBlock>> {
        let r = rig.qmp(
            node,
            r#"{"execute": "human-monitor-command", "arguments": {"command-line": "info ramblock"}}"#,
        )?;
        oracle::parse_ramblocks(&qmp::hmp_text(&r)?)
    };
    let (pinfo, sinfo) = (info(rig, PRIMARY)?, info(rig, STANDBY)?);
    oracle::check_block_list(&pinfo, SHARED_BLOCK, &list)?;
    oracle::check_block_list(&sinfo, SHARED_BLOCK, &list)?;
    let shipped_path = store.join(receiver::BLOCKS);
    let mut shipped =
        fs::read(&shipped_path).map_err(|e| format!("{}: {e}", shipped_path.display()))?;
    let mut report = String::new();
    let planted = if plant {
        let records = oracle::parse_blocks_section(&shipped)?;
        let (_, start, len) = records
            .iter()
            .find(|r| r.0 == PLANT_BLOCK)
            .ok_or_else(|| format!("plant void: no {PLANT_BLOCK} in the shipped blocks"))?
            .clone();
        let spec = list
            .iter()
            .find(|s| s.name == PLANT_BLOCK)
            .ok_or("plant block not listed")?;
        // QEMU refuses pmemsave while it waits for an incoming load.
        let own_path = oracle::BlockSpec {
            path: oracle::BlockPath::ProcMem,
            ..spec.clone()
        };
        let own = read_block(rig, STANDBY, &own_path, &sinfo, scratch)?;
        let off = (0..len.min(own.len()))
            .find(|&i| shipped[start + i] != own[i])
            .ok_or_else(|| {
                format!("plant void: the shipped {PLANT_BLOCK} equals the standby's own")
            })?;
        shipped[start + off] = own[off];
        report.push_str(&format!("planted-drop-rom-byte {PLANT_BLOCK} +{off:#x}\n"));
        Some((PLANT_BLOCK.to_string(), off))
    } else {
        None
    };
    let load = scratch.join("blocks-to-load");
    fs::write(&load, &shipped).map_err(|e| format!("{}: {e}", load.display()))?;
    promote::load_blocks(&mut OnNode { rig, node: STANDBY }, &load)?;
    promote::load_device_state(&mut OnNode { rig, node: STANDBY }, dev.0, dev.1)?;
    let mut diffs = Vec::new();
    for spec in &list {
        let p = read_block(rig, PRIMARY, spec, &pinfo, scratch)?;
        let s = read_block(rig, STANDBY, spec, &sinfo, scratch)?;
        let path = match spec.path {
            oracle::BlockPath::Pmemsave(g) => format!("pmemsave {g:#x}"),
            oracle::BlockPath::ProcMem => "proc-mem".to_string(),
        };
        let kind = if spec.mutable { "mutable" } else { "static" };
        let first = (p.len() != s.len())
            .then_some(p.len().min(s.len()))
            .or_else(|| p.iter().zip(&s).position(|(a, b)| a != b));
        match first {
            None => report.push_str(&format!(
                "rom-equal {} {kind} {path} {:#x}\n",
                spec.name,
                p.len()
            )),
            Some(off) => {
                let n = p.iter().zip(&s).filter(|(a, b)| a != b).count();
                report.push_str(&format!(
                    "rom-differs {} +{off:#x} {kind} {path} bytes {n}\n",
                    spec.name
                ));
                diffs.push((spec.name.clone(), off, n));
            }
        }
    }
    let outcome = match (&diffs[..], &planted) {
        ([], _) => "equal".to_string(),
        ([(b, off, 1)], Some((pb, poff))) if b == pb && off == poff => {
            "names-dropped-rom-byte".to_string()
        }
        _ => format!("rom-differs-{}", diffs.len()),
    };
    Ok((outcome, report))
}

/// One non-shared block of `node`, read through `spec`'s path, never
/// through migration: `pmemsave` of its guest address range, or QEMU's
/// memory at the block's HVA (`/proc/<pid>/mem`; the rig is QEMU's
/// ancestor, so ptrace scope 1 allows it).
fn read_block(
    rig: &mut Rig,
    node: &str,
    spec: &oracle::BlockSpec,
    info: &[oracle::RamBlock],
    scratch: &Path,
) -> Result<Vec<u8>> {
    let b = info
        .iter()
        .find(|b| b.name == spec.name)
        .ok_or_else(|| format!("{node}: no RAM block {}", spec.name))?;
    let len = usize::try_from(b.used).map_err(|e| e.to_string())?;
    match spec.path {
        oracle::BlockPath::Pmemsave(gpa) => {
            let f = scratch.join(format!("pmemsave-{node}-{gpa:x}"));
            rig.qmp(
                node,
                &format!(
                    r#"{{"execute": "pmemsave", "arguments": {{"val": {gpa}, "size": {len}, "filename": "{}"}}}}"#,
                    f.display()
                ),
            )?;
            fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))
        }
        oracle::BlockPath::ProcMem => {
            use std::os::unix::fs::FileExt;
            let mem = format!("/proc/{}/mem", rig.qemu_pid(node)?);
            let f = fs::File::open(&mem).map_err(|e| format!("{mem}: {e}"))?;
            let mut buf = vec![0u8; len];
            f.read_exact_at(&mut buf, b.hva)
                .map_err(|e| format!("{mem} at {:#x} ({}): {e}", b.hva, spec.name))?;
            Ok(buf)
        }
    }
}

/// Stock save of the stopped `node` to `file` (device state only where
/// guest RAM is a shared file and x-ignore-shared is set; the stream's RAM
/// section then lists the non-shared blocks). Bandwidth unlimited (the
/// default throttles even a stopped save); returns once the migration
/// completed and the VM is `postmigrate`, so a `cont` that follows is not
/// overridden.
fn device_save(rig: &mut Rig, node: &str, file: &Path) -> Result<()> {
    promote::device_save(&mut OnNode { rig, node }, file)
}

/// PoC-C: `x-bennu-cut` of the stopped primary into `cut`, its device
/// state (the payload's tail) into `dev`.
fn later_fork_cut(rig: &mut Rig, cut: &Path, dev: &Path) -> Result<()> {
    let reply = rig.qmp(
        PRIMARY,
        &format!(
            r#"{{"execute": "x-bennu-cut", "arguments": {{"filename": "{}"}}}}"#,
            cut.display()
        ),
    )?;
    let blob = usize::try_from(qmp::field_u64(&reply, "blob")?).map_err(|e| e.to_string())?;
    let payload = fs::read(cut).map_err(|e| format!("{}: {e}", cut.display()))?;
    let tail = payload.len().checked_sub(blob).ok_or_else(|| {
        format!(
            "{}: shorter than its {blob} bytes of device state",
            cut.display()
        )
    })?;
    fs::write(dev, &payload[tail..]).map_err(|e| format!("{}: {e}", dev.display()))
}

/// The RAM verdict in the words of `acceptance/oracle.expected`. Pure.
/// `--plant skip-seed-pass`: `names-skipped-pass` when pages differ and
/// every one is a page of the skipped pass (page indices `skipped` of a
/// `ram_size` RAM block). Pure.
fn skipped_outcome(d: &[oracle::PageDiff], skipped: &[u64], ram_size: u64) -> String {
    let page = |g| oracle::offset(g, ram_size) / crate::delta::PAGE as u64;
    let all_skipped = d
        .iter()
        .all(|p| skipped.binary_search(&page(p.gpa)).is_ok());
    match d {
        [] => "equal".into(),
        _ if all_skipped => "names-skipped-pass".into(),
        _ => format!("differs-{}-pages", d.len()),
    }
}

/// `--plant no-restart`: `names-unseeded-pages` when pages differ and the
/// standby holds every one of them as zero (never seeded); `equal` or
/// `differs-<n>-pages` otherwise.
fn unseeded_outcome(d: &[oracle::PageDiff], standby: &Path, ram_size: u64) -> Result<String> {
    use std::os::unix::fs::FileExt;
    let f = fs::File::open(standby).map_err(|e| format!("{}: {e}", standby.display()))?;
    let mut page = vec![0u8; crate::delta::PAGE];
    let mut all_zero = true;
    for p in d {
        f.read_exact_at(&mut page, oracle::offset(p.gpa, ram_size))
            .map_err(|e| format!("{}: {e}", standby.display()))?;
        all_zero &= page.iter().all(|&b| b == 0);
    }
    Ok(match d {
        [] => "equal".into(),
        _ if all_zero => "names-unseeded-pages".into(),
        _ => format!("differs-{}-pages", d.len()),
    })
}

/// A file of u64 LE page indices, as QEMU writes them.
pub(crate) fn read_index(p: &Path) -> Result<Vec<u64>> {
    let raw = fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(raw
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| u64::from_le_bytes(*b))
        .collect())
}

fn ram_outcome(d: &[oracle::PageDiff], dropped: Option<&str>) -> String {
    match (d, dropped) {
        ([], _) => "equal".into(),
        ([one], Some(gpa)) if format!("{:#x}", one.gpa) == gpa => "names-dropped-page".into(),
        _ => format!("differs-{}-pages", d.len()),
    }
}

/// The expected outcome of `scenario`: exactly one line names it.
pub(crate) fn oracle_case(text: &str, scenario: &str) -> Result<String> {
    let found: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.strip_prefix(scenario)?.strip_prefix(' '))
        .collect();
    match found[..] {
        [one] => Ok(one.trim().to_string()),
        _ => Err(format!(
            "acceptance/oracle.expected: {} lines for '{scenario}', want 1",
            found.len()
        )),
    }
}

/// The standby's current `receiver.log`: in `out`, or, once its node agent
/// started later standbys, in the directory of the newest (its node log
/// names it, `node.rs`).
pub(crate) fn receiver_log(out: &Path) -> PathBuf {
    fs::read_to_string(out.join(crate::node::log_name(STANDBY)))
        .ok()
        .and_then(|l| {
            crate::node::roles(&l)
                .into_iter()
                .rev()
                .find(|(_, role, _, _)| role == "standby")
                .map(|(_, _, _, dir)| dir)
        })
        .unwrap_or_else(|| out.to_path_buf())
        .join("receiver.log")
}

/// [`receiver_log`], read.
pub(crate) fn read_receiver_log(out: &Path) -> Result<String> {
    let p = receiver_log(out);
    fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
}

pub(crate) fn read(out: &Path, f: &str) -> Result<String> {
    fs::read_to_string(out.join(f)).map_err(|e| format!("{f}: {e}"))
}

/// Start the receiver in the standby's namespace, committing into
/// `store`; with `ram`, the PoC-A2 receiver applying batches to that file.
/// `armed`: extra arguments of a plant or hook armed later through stdin
/// ([`arm_receiver`]).
pub(crate) fn start_receiver(
    rig: &mut Rig,
    out: &Path,
    store: &Path,
    ram: Option<&Path>,
    armed: &[&str],
) -> Result<Child> {
    start_receiver_on(rig, out, store, ram, armed, STANDBY)
}

/// [`start_receiver`] on `node` (TASK-0116: the old primary's, rejoining),
/// its log and stderr in `out`.
pub(crate) fn start_receiver_on(
    rig: &mut Rig,
    out: &Path,
    store: &Path,
    ram: Option<&Path>,
    armed: &[&str],
    node: &str,
) -> Result<Child> {
    let exe = rig.exe().to_string_lossy().into_owned();
    let listen = format!("{}:{RECEIVER_PORT}", repl_addr_of(node));
    let (dir, log) = (
        store.to_string_lossy().into_owned(),
        out.join("receiver.log").to_string_lossy().into_owned(),
    );
    let ram = ram.map(|r| r.to_string_lossy().into_owned());
    let mut argv = vec![
        exe.as_str(),
        "receive",
        "--listen",
        &listen,
        "--dir",
        &dir,
        "--log",
        &log,
    ];
    if let Some(r) = &ram {
        argv.extend(["--ram", r]);
    }
    argv.extend(armed);
    let stderr = out.join("receiver.stderr");
    let mut c = if !armed.is_empty() {
        rig.spawn_piped(node, &argv, &stderr)?
    } else {
        rig.spawn_logged(node, &argv, &stderr)?
    };
    let mut first = String::new();
    BufReader::new(c.stdout.take().expect("piped"))
        .read_line(&mut first)
        .map_err(|e| format!("receiver: {e}"))?;
    if !first.starts_with("listening") {
        let _ = c.kill();
        let _ = c.wait();
        return Err(format!(
            "receiver did not start: {first}{}",
            fs::read_to_string(out.join("receiver.stderr")).unwrap_or_default()
        ));
    }
    Ok(c)
}

/// Arm the receiver's plant or crash-point hook with `word`; returns once
/// it logged `<t> armed`, with that stamp.
pub(crate) fn arm_receiver(recv: &mut Child, out: &Path, word: &str) -> Result<u64> {
    recv.stdin
        .as_mut()
        .ok_or("receiver started without a plant or hook")?
        .write_all(format!("{word}\n").as_bytes())
        .map_err(|e| format!("receiver stdin: {e}"))?;
    wait_armed(out)
}

/// [`arm_receiver`] through the standby's node agent.
pub(crate) fn arm_node_receiver(node: &mut Supervisor, out: &Path, word: &str) -> Result<u64> {
    node.say_word(word)?;
    wait_armed(out)
}

/// The stamp of `receiver.log`'s `armed` line, once there.
fn wait_armed(out: &Path) -> Result<u64> {
    let deadline = Instant::now() + SUPERVISOR_TIMEOUT;
    loop {
        let log = read_receiver_log(out)?;
        if let Some(t) = log.lines().find_map(|l| l.strip_suffix(" armed")) {
            return t
                .parse()
                .map_err(|e| format!("receiver.log armed stamp '{t}': {e}"));
        }
        if Instant::now() > deadline {
            return Err("receiver did not confirm the plant".into());
        }
        thread::sleep(POLL);
    }
}

/// The first planted ACK before publication in `receiver.log`. Pure.
fn first_planted_ack(log: &str) -> Result<Option<u64>> {
    log.lines()
        .find(|l| l.contains(" planted-ack-before-publication "))
        .map(|l| {
            l.split(' ')
                .next()
                .and_then(|t| t.parse().ok())
                .ok_or_else(|| format!("receiver.log: no stamp in '{l}'"))
        })
        .transpose()
}

/// PoC-A2: start the standby's QEMU now, resident and paused (`-S
/// -incoming defer`) on the shared RAM file `ram`, which the receiver
/// keeps current; it loads only at promotion. Announce is off (QEMU
/// announces at the end of a load even while paused) and RAM stays out of
/// the stream it will load. Returns when QEMU was started.
pub(crate) fn start_resident(
    rig: &mut Rig,
    out: &Path,
    ram: &Path,
    knobs: crate::qemu::Knobs,
) -> Result<u64> {
    let t = now_ns();
    rig.start_incoming(STANDBY, GUEST_IP, GUEST_MAC, knobs, Some(ram))?;
    check_target_cmdline(out)?;
    rig.qmp(STANDBY, crate::supervisor::X_IGNORE_SHARED)?;
    rig.qmp(STANDBY, ANNOUNCE_OFF)?;
    Ok(t)
}

/// The standby's command line is the primary's plus `-S -incoming defer`.
pub(crate) fn check_target_cmdline(out: &Path) -> Result<()> {
    let cmdline = |n: &str| read(out, &format!("vm-{n}/qemu.cmdline"));
    let (p, s) = (cmdline(PRIMARY)?, cmdline(STANDBY)?);
    ensure(s == p.replace('\n', " -S -incoming defer\n"), || {
        format!("standby command line is not the primary's plus -S -incoming defer:\n{p}{s}")
    })
}

/// TASK-0135: ping the guest from the client while a node is being
/// protected (`pinger.rs`); [`stop_seed_pinger`] once its first cut is
/// acknowledged.
pub(crate) fn start_seed_pinger(rig: &mut Rig, out: &Path) -> Result<(Child, PathBuf)> {
    let (exe, log) = (
        rig.exe().to_string_lossy().into_owned(),
        out.join("seed-pings"),
    );
    let (to, l) = (GUEST_IP.to_string(), log.to_string_lossy().into_owned());
    let argv = [
        exe.as_str(),
        "pinger",
        "--to",
        &to,
        "--interval-ms",
        "10",
        "--log",
        &l,
    ];
    Ok((
        rig.spawn_logged(CLIENT, &argv, &out.join("pinger.stderr"))?,
        log,
    ))
}

/// Kill the pinger and write `seed-hold` from its log: the longest the
/// client waited for a guest reply across the seed.
pub(crate) fn stop_seed_pinger((mut c, log): (Child, PathBuf), out: &Path) -> Result<()> {
    if let Some(st) = c.try_wait().map_err(|e| format!("pinger: {e}"))? {
        return Err(format!("pinger ended early ({st}), see pinger.stderr"));
    }
    c.kill().map_err(|e| format!("pinger: {e}"))?;
    c.wait().map_err(|e| format!("pinger: {e}"))?;
    let text = fs::read_to_string(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let s = crate::pinger::summary(&text)?;
    ensure(s.echoes > 0, || {
        "seed pinger: no echo answered or lost".to_string()
    })?;
    let hold = format!(
        "bennu-seed-hold 1\nechoes {}\nlost {}\nmax-rtt-ms {:.1}\n",
        s.echoes,
        s.lost,
        s.max_rtt_us as f64 / 1000.0
    );
    write_new(&out.join("seed-hold"), &hold)?;
    say(&format!("seed hold: {}", hold.replace('\n', "; ")));
    Ok(())
}

/// The primary's replication address: what the detector's liveness probe
/// asks (TASK-0113).
pub(crate) fn probe_addr() -> String {
    repl_addr_of(PRIMARY).to_string()
}

pub(crate) fn heartbeat_addr() -> String {
    format!("{}:{}", repl_addr(), topo::HEARTBEAT_PORT)
}

fn repl_addr() -> std::net::Ipv4Addr {
    repl_addr_of(STANDBY)
}

/// `node`'s replication address: on the replication segment, or the
/// WireGuard tunnel's once a `-wg` cell brought it up ([`crate::tunnel`]).
pub(crate) fn repl_addr_of(node: &str) -> std::net::Ipv4Addr {
    if crate::tunnel::enabled() {
        return crate::tunnel::addr(node);
    }
    topo::addr(node, topo::Segment::Repl).expect("a data node has a replication address")
}

/// A process the rig talks to: the running supervisor, or a node agent
/// (`node.rs`), whose role's process has its stdin and stdout: the
/// process, its stdin (the plant trigger) and its stdout lines.
pub(crate) struct Supervisor {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: PathBuf,
}

/// Supervisor options beyond the fixed ones.
pub(crate) struct SupArgs<'a> {
    /// PoC-A2 and PoC-C: the primary's shared RAM file.
    pub(crate) ram: Option<&'a Path>,
    /// `--capture` (`None`: the supervisor's default for `ram`).
    pub(crate) capture: Option<&'a str>,
    pub(crate) plant: Option<&'a str>,
    /// `--policy` (`None`: the supervisor's default, [`crate::policy::DEFAULT`]).
    pub(crate) policy: Option<&'a str>,
    /// `--gate` (`None`: netlink).
    pub(crate) gate: Option<&'a str>,
    pub(crate) epochs: Option<u64>,
    /// Oracle runs: the copy of RAM at the last cut.
    pub(crate) reference: Option<&'a Path>,
    /// `--victim`: the guest address of the marker page.
    pub(crate) victim: Option<u64>,
    /// `--keep-dev`: the device state of each epoch, as cut.
    pub(crate) keep_dev: Option<&'a Path>,
    /// `--keep-ram`: a plain copy of RAM at each cut (crash points).
    pub(crate) keep_ram: Option<&'a Path>,
    /// `--crash-point`: a supervisor-side hook, armed through stdin.
    pub(crate) crash_point: Option<&'a str>,
    /// `--heartbeat`: heartbeats to the standby's detector every
    /// [`HEARTBEAT_MS`].
    pub(crate) heartbeat: bool,
    /// `false`: `--fuse no`, every cut unfused (stop, cut, cont).
    pub(crate) fuse: bool,
    /// `--frames` (PoC-J): each batch carries its epoch's held frames.
    pub(crate) frames: bool,
    /// `--pages` (PoC-H; `None`: raw).
    pub(crate) pages: Option<&'a str>,
    /// `--inflight` (PoC-G; `None`: one batch in flight).
    pub(crate) inflight: Option<u64>,
    /// `--period-ms` (`None`: [`PERIOD_MS`]).
    pub(crate) period_ms: Option<u64>,
    /// `--preship R,K` (PoC-F; `None`: no pre-ship rounds).
    pub(crate) preship: Option<&'a str>,
    /// `--background-ms` (output-bg; `None`: the supervisor's default).
    pub(crate) background_ms: Option<u64>,
    /// `--live-seed N` (TASK-0127; `None`: the first cut reads all RAM).
    pub(crate) live_seed: Option<u8>,
    /// TASK-0116: roles swapped after a failover: the supervisor runs on
    /// the standby node (the new primary) and ships to a receiver on the
    /// primary node; its logs go to this directory.
    pub(crate) swapped: Option<&'a Path>,
    /// `--seed-base FILE` (TASK-0116): page indices the first live seed
    /// pass adds to QEMU's dirty set (the old primary's).
    pub(crate) seed_base: Option<&'a Path>,
    /// `--unprotected-after` (`None`: the supervisor's default, 1000 ms
    /// with a witness).
    pub(crate) unprotected_after: Option<&'a str>,
}

pub(crate) fn start_supervisor(
    rig: &mut Rig,
    out: &Path,
    store: &Path,
    a: &SupArgs,
) -> Result<Supervisor> {
    let exe = rig.exe().to_string_lossy().into_owned();
    let s = |p: PathBuf| p.to_string_lossy().into_owned();
    let (node, peer, logs) = match a.swapped {
        Some(dir) => (STANDBY, PRIMARY, dir),
        None => (PRIMARY, STANDBY, out),
    };
    let file = if a.capture.is_some_and(|c| c.starts_with("cut")) {
        store.join("cut")
    } else if a.ram.is_some() {
        store.join(DEVSTATE)
    } else {
        store.join("checkpoint")
    };
    let (vm_dir, gate_log, file, log) = (
        s(out.join(format!("vm-{node}"))),
        s(rig.gate_log_path()),
        s(file),
        s(logs.join("supervisor.log")),
    );
    let standby = format!("{}:{RECEIVER_PORT}", repl_addr_of(peer));
    let period = a.period_ms.unwrap_or(PERIOD_MS).to_string();
    let ram = a.ram.map(|r| r.to_string_lossy().into_owned());
    let epochs = a.epochs.map(|n| n.to_string());
    let reference = a.reference.map(|r| r.to_string_lossy().into_owned());
    let victim = a.victim.map(|v| format!("{v:#x}"));
    let mut argv = vec![
        exe.as_str(),
        "supervise",
        "--vm-dir",
        &vm_dir,
        "--gate-log",
        &gate_log,
        "--standby",
        &standby,
        "--period-ms",
        &period,
        "--file",
        &file,
        "--log",
        &log,
    ];
    if let Some(r) = &ram {
        argv.extend(["--ram", r]);
    }
    if let Some(c) = a.capture {
        argv.extend(["--capture", c]);
    }
    if let Some(p) = a.plant {
        argv.extend(["--plant", p]);
    }
    if let Some(p) = a.policy {
        argv.extend(["--policy", p]);
    }
    if let Some(g) = a.gate {
        argv.extend(["--gate", g]);
    }
    if let Some(n) = &epochs {
        argv.extend(["--epochs", n]);
    }
    if let Some(r) = &reference {
        argv.extend(["--reference", r]);
    }
    if let Some(v) = &victim {
        argv.extend(["--victim", v]);
    }
    let keep_dev = a.keep_dev.map(|d| d.to_string_lossy().into_owned());
    if let Some(d) = &keep_dev {
        argv.extend(["--keep-dev", d]);
    }
    let keep_ram = a.keep_ram.map(|d| d.to_string_lossy().into_owned());
    if let Some(d) = &keep_ram {
        argv.extend(["--keep-ram", d]);
    }
    if let Some(p) = a.crash_point {
        argv.extend(["--crash-point", p]);
    }
    let (hb_to, hb_ms) = (heartbeat_addr(), HEARTBEAT_MS.to_string());
    // The same heartbeats to the witness (PRD decision 15).
    let wit_to = crate::fence::witness_addr().to_string();
    // The witness's initial lease: this node holds term 1.
    let term = crate::fence::FIRST_TERM.to_string();
    if a.heartbeat {
        argv.extend([
            "--heartbeat",
            &hb_to,
            "--heartbeat-ms",
            &hb_ms,
            "--witness-heartbeat",
            &wit_to,
        ]);
        argv.extend(["--term", &term, "--node", node]);
        if let Some(u) = a.unprotected_after {
            argv.extend(["--unprotected-after", u]);
        }
    }
    if !a.fuse {
        argv.extend(["--fuse", "no"]);
    }
    if a.frames {
        argv.extend(["--frames", "yes"]);
    }
    if let Some(p) = a.pages {
        argv.extend(["--pages", p]);
    }
    let inflight = a.inflight.map(|k| k.to_string());
    if let Some(k) = &inflight {
        argv.extend(["--inflight", k]);
    }
    if let Some(p) = a.preship {
        argv.extend(["--preship", p]);
    }
    let background = a.background_ms.map(|b| b.to_string());
    if let Some(b) = &background {
        argv.extend(["--background-ms", b]);
    }
    let live_seed = a.live_seed.map(|n| n.to_string());
    if let Some(n) = &live_seed {
        argv.extend(["--live-seed", n]);
    }
    let seed_base = a.seed_base.map(|p| p.to_string_lossy().into_owned());
    if let Some(p) = &seed_base {
        argv.extend(["--seed-base", p]);
    }
    let stderr = logs.join("supervisor.stderr");
    let child = rig.spawn_piped(node, &argv, &stderr)?;
    Ok(Supervisor::wrap(child, stderr))
}

impl Supervisor {
    /// Talk to `child` (its stdout lines read on a thread of their own;
    /// none if taken already); `stderr` explains its end.
    pub(crate) fn wrap(mut child: Child, stderr: PathBuf) -> Supervisor {
        let (tx, lines) = mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || {
                for l in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
            });
        }
        Supervisor {
            stdin: child.stdin.take(),
            child,
            lines,
            stderr,
        }
    }

    /// The process itself (of a node agent: the agent, not its children).
    pub(crate) fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Write `word` to its stdin (through a node agent: its role's
    /// process reads it).
    pub(crate) fn say_word(&mut self, word: &str) -> Result<()> {
        self.stdin
            .as_mut()
            .ok_or("started without stdin")?
            .write_all(format!("{word}\n").as_bytes())
            .map_err(|e| format!("stdin: {e}"))
    }

    /// The next stdout line starting with `word`; lines of other kinds
    /// are skipped. Fails if the supervisor exits or is silent for
    /// `timeout`.
    /// The stdout lines already there (none skipped by a `wait_line` since).
    pub(crate) fn drain_lines(&mut self) -> Vec<String> {
        self.lines.try_iter().collect()
    }

    /// The first line starting with `word` among those already there
    /// (others are skipped), without waiting; an error once stdout closed.
    pub(crate) fn poll_line(&mut self, word: &str) -> Result<Option<String>> {
        loop {
            match self.lines.try_recv() {
                Ok(l) if l.split(' ').next() == Some(word) => return Ok(Some(l)),
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(e) => return Err(self.explain(format!("no '{word}' line: {e}"))),
            }
        }
    }

    pub(crate) fn wait_line(&mut self, word: &str, timeout: Duration) -> Result<String> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(l) if l.split(' ').next() == Some(word) => return Ok(l),
                Ok(_) => {}
                Err(e) => {
                    return Err(self.explain(format!("supervisor: no '{word}' line: {e}")));
                }
            }
        }
    }

    /// `e`, with the supervisor's exit status and stderr if it died: a
    /// stalled client is usually a dead supervisor.
    pub(crate) fn explain(&mut self, e: String) -> String {
        match self.child.try_wait() {
            Ok(Some(st)) => format!(
                "{e}\nsupervisor exited {st}: {}",
                fs::read_to_string(&self.stderr).unwrap_or_default()
            ),
            _ => e,
        }
    }

    /// Planted: tell the supervisor to release every later epoch early;
    /// returns once it confirmed (`armed <t>`), with that stamp.
    pub(crate) fn arm(&mut self, word: &str) -> Result<u64> {
        self.stdin
            .as_mut()
            .expect("piped")
            .write_all(format!("{word}\n").as_bytes())
            .map_err(|e| format!("supervisor stdin: {e}"))?;
        let line = self.wait_line("armed", SUPERVISOR_TIMEOUT)?;
        stamp(&line)
    }

    /// Every stdout line received so far, without waiting.
    fn drain(&mut self) -> Vec<String> {
        self.lines.try_iter().collect()
    }

    /// Wait until the supervisor exits on its own.
    fn wait_exit(&mut self, timeout: Duration) -> Result<std::process::ExitStatus> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(st) = self.child.try_wait().map_err(|e| e.to_string())? {
                return Ok(st);
            }
            if Instant::now() > deadline {
                return Err(format!("supervisor still running after {timeout:?}"));
            }
            thread::sleep(POLL);
        }
    }

    /// Detection runs, after the kill: the supervisor may have ended on its
    /// own (its QEMU or its receiver gone); kill it if not. Returns how it
    /// ended, for the run's output.
    pub(crate) fn end(&mut self) -> Result<String> {
        if let Some(st) = self.child.try_wait().map_err(|e| e.to_string())? {
            let err = fs::read_to_string(&self.stderr).unwrap_or_default();
            return Ok(format!("exited {st}: {}", err.trim_end()));
        }
        self.kill().map(|()| "killed".to_string())
    }

    fn kill(&mut self) -> Result<()> {
        if let Some(st) = self.child.try_wait().map_err(|e| e.to_string())? {
            return Err(self.explain(format!("supervisor already exited ({st}) at the kill")));
        }
        crate::rig::stop_tree(&mut self.child).map_err(|e| format!("kill supervisor: {e}"))
    }
}

/// The rig's own QMP connection to `node`'s QEMU, as a promotion
/// [`Monitor`]; its commands go to `commands.log`.
pub(crate) struct OnNode<'a> {
    pub(crate) rig: &'a mut Rig,
    pub(crate) node: &'a str,
}

impl Monitor for OnNode<'_> {
    fn execute(&mut self, cmd: &str) -> Result<String> {
        self.rig.qmp(self.node, cmd)
    }
}

/// The rig's own promotion mark: a rig-form `promoted <standby>` line.
fn rig_promoted(n: &mut OnNode) -> Result<u64> {
    n.rig.event(|t| RigEvent::Promoted {
        t,
        node: STANDBY.to_string(),
        seen: None,
    })
}

/// Promote the standby from its last whole checkpoint: stop the receiver
/// (an incomplete staging file is never named by `current`), start QEMU
/// `-S -incoming defer` with the primary's command line, load the file,
/// `cont`, log `promoted`, announce. Announce rounds are 0 while loading,
/// so the announce comes after `promoted`, as in the migration journey.
fn promote(
    rig: &mut Rig,
    out: &Path,
    recv: &mut Child,
    store: &Path,
    resave: bool,
) -> Result<Promotion> {
    stop_receiver(recv)?;
    let start = now_ns();
    let (epoch, file) = receiver::current(store)?;
    let bytes = file_len(&file)?;
    let qemu_start = now_ns();
    rig.start_incoming(
        STANDBY,
        GUEST_IP,
        GUEST_MAC,
        crate::qemu::Knobs::default(),
        None,
    )?;
    let qmp_up = now_ns();
    check_target_cmdline(out)?;
    rig.qmp(STANDBY, ANNOUNCE_OFF)?;
    let prepare = vec![
        ("split-promote-cmd-ms", qemu_start),
        ("split-qemu-start-ms", qmp_up),
    ];
    promote::load_and_cont(
        &mut OnNode { rig, node: STANDBY },
        epoch,
        bytes,
        &file,
        start,
        prepare,
        resave.then(|| store.join(promote::RESAVE)).as_deref(),
        rig_promoted,
    )
}

/// PoC-A2: the rig promotes the resident standby ([`promote::resident`]),
/// after stopping its receiver, and logs `promoted` itself.
#[allow(clippy::too_many_arguments)]
fn promote_resident(
    rig: &mut Rig,
    recv: &mut Child,
    store: &Path,
    ram: &Path,
    blocks: bool,
    log: &Path,
    snapshot: Option<&Path>,
    resave: bool,
) -> Result<Promotion> {
    stop_receiver(recv)?;
    promote::resident(
        &mut OnNode { rig, node: STANDBY },
        store,
        ram,
        log,
        blocks,
        snapshot,
        resave,
        ("split-promote-cmd-ms", now_ns()),
        rig_promoted,
    )
}

/// Detection runs: wait until the receiver, whose detector promoted the
/// standby, exited 0; then its report from `receiver.log` (timing split
/// only; the rig observes the promotion itself, [`observe_promotion`]).
pub(crate) fn detected_promotion(
    out: &Path,
    recv: &mut Child,
    store: &Path,
    resave: bool,
) -> Result<(Promotion, detect::Heard)> {
    let deadline = Instant::now() + DETECT_PROMOTE_TIMEOUT;
    // A receiver ends once promoted; under a node agent (`recv`) only the
    // receiver ends, so its log line says it.
    let promoted = || -> bool {
        fs::read_to_string(receiver_log(out)).is_ok_and(|l| {
            l.lines()
                .any(|l| l.split(' ').nth(1) == Some("self-promoted"))
        })
    };
    let st = loop {
        if let Some(st) = recv.try_wait().map_err(|e| format!("receiver: {e}"))? {
            break Some(st);
        }
        if promoted() {
            break None;
        }
        if Instant::now() > deadline {
            crate::rig::stop_tree(recv)?;
            return Err(format!(
                "the standby's detector did not promote within {DETECT_PROMOTE_TIMEOUT:?}"
            ));
        }
        thread::sleep(POLL);
    };
    if let Some(st) = st {
        ensure(st.success(), || {
            format!(
                "receiver exited {st}: {}",
                fs::read_to_string(out.join("receiver.stderr")).unwrap_or_default()
            )
        })?;
    }
    let (_, heard, mut p) = detect::parse_report(&read_receiver_log(out)?)?
        .ok_or("receiver exited 0 without a detection in receiver.log")?;
    p.resave = resave.then(|| store.join(promote::RESAVE));
    Ok((p, heard))
}

/// A detection run's promotion went through the witness (TASK-0092): by
/// the receiver's log, no batch committed after the detection (it stops
/// acks for good, H-174fae63) and the grant precedes the self-promotion;
/// by the rig's, the fence of the primary (its `fence` or the
/// `fence-after-kill` note) precedes the RARP at `rarp`. Returns a
/// summary. Pure.
pub(crate) fn granted_before_promoted(
    receiver_log: &str,
    rig_log: &str,
    rarp: u64,
) -> Result<String> {
    let stamp_of = |word: &str| {
        receiver_log.lines().find_map(|l| {
            let mut w = l.split(' ');
            let t = w.next()?.parse::<u64>().ok()?;
            (w.next() == Some(word)).then_some(t)
        })
    };
    let detected = stamp_of("detected").ok_or("receiver.log: no detected line")?;
    let late: Vec<&str> = receiver_log
        .lines()
        .filter(|l| {
            let mut w = l.split(' ');
            let t = w.next().and_then(|t| t.parse::<u64>().ok());
            t.is_some_and(|t| t > detected) && w.next() == Some("committed")
        })
        .collect();
    ensure(late.is_empty(), || {
        format!("committed after the detection at {detected}: {late:?}")
    })?;
    let granted = stamp_of("granted").ok_or("receiver.log: no grant")?;
    let promoted = stamp_of("self-promoted").ok_or("receiver.log: no self-promoted line")?;
    ensure(granted < promoted, || {
        format!("self-promoted at {promoted}, before the grant at {granted}")
    })?;
    let fence = crate::rig::fence_stamp(rig_log, PRIMARY)
        .ok_or("rig.log: no fence of the primary (fence or fence-after-kill)")?;
    ensure(fence < rarp, || {
        format!("fence at {fence}, RARP at {rarp}: not fenced first")
    })?;
    Ok(format!(
        "detected {detected}, fence {fence}, granted {granted}, RARP {rarp}: promoted through \
         the grant; nothing committed after the detection"
    ))
}

/// The rig's own evidence of a self-promotion: the standby's first RARP
/// in the capture, logged as `promoted <standby> rarp <t>` (stamped now,
/// after the captures stopped). Returns its frame time.
pub(crate) fn observe_promotion(rig: &mut Rig, seen: &[capture::Seen]) -> Result<u64> {
    let t = capture::first_rarp(seen, GUEST_MAC, STANDBY, 0)
        .ok_or_else(|| format!("no RARP of {STANDBY} in the capture: promotion not observed"))?;
    rig.event(|now| RigEvent::Promoted {
        t: now,
        node: STANDBY.to_string(),
        seen: Some((bennu_harness::rig_log::Seen::Rarp, t)),
    })?;
    Ok(t)
}

/// Detection runs: the rig logged no promotion of its own and sent the
/// standby no promotion command; the receiver's detector did it all.
pub(crate) fn rig_did_not_promote(out: &Path) -> Result<()> {
    let own = read(out, "rig.log")?
        .lines()
        .filter(|l| l.split(' ').skip(1).eq(["promoted", STANDBY]))
        .count();
    let prefix = format!("{STANDBY}: qmp ");
    let commands: Vec<String> = read(out, "commands.log")?
        .lines()
        .filter(|l| l.starts_with(&prefix))
        .filter(|l| {
            [
                "\"cont\"",
                "migrate-incoming",
                "x-bennu-load-blocks",
                "announce-self",
            ]
            .iter()
            .any(|c| l.contains(c))
        })
        .map(String::from)
        .collect();
    ensure(own == 0 && commands.is_empty(), || {
        format!("the rig promoted: {own} rig-form promoted line(s); commands: {commands:?}")
    })
}

/// The detection lines of the `poc` artifact: the standby's last
/// heartbeat and detection (its own report), the observed promotion and
/// the next reply, from the kill (ms, negative before it). Pure.
fn render_detection(t: &Times, p: &Promotion, h: &detect::Heard) -> String {
    let ms = |at: u64| format!("{:.3}", (at as i128 - t.kill as i128) as f64 / 1e6);
    format!(
        "heartbeat-ms {HEARTBEAT_MS}\n\
         detect-timeout-ms {DETECT_TIMEOUT_MS}\n\
         last-heartbeat-seq {}\n\
         last-heartbeat-sent-t {}\n\
         last-heartbeat-recv-t {}\n\
         kill-to-last-heartbeat-sent-ms {}\n\
         kill-to-detected-ms {}\n\
         kill-to-promoted-ms {}\n\
         kill-to-next-reply-ms {}\n",
        h.seq,
        h.sent_t,
        h.recv_t,
        ms(h.sent_t),
        ms(p.start),
        ms(p.promoted),
        t.client_next_ack.map_or("none".to_string(), ms),
    )
}

/// The first `receiver.log` line whose event (after the stamp) is `word`,
/// waiting up to `timeout` for it.
pub(crate) fn wait_receiver_line(out: &Path, word: &str, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(l) = read_receiver_log(out)?
            .lines()
            .find(|l| l.split(' ').nth(1) == Some(word))
        {
            return Ok(l.to_string());
        }
        if Instant::now() > deadline {
            return Err(format!("receiver.log: no '{word}' line within {timeout:?}"));
        }
        thread::sleep(POLL);
    }
}

/// Wait until `receiver.log` says `applied <epoch>`.
pub(crate) fn wait_applied(out: &Path, epoch: u64) -> Result<()> {
    let want = format!(" applied {epoch}");
    let deadline = Instant::now() + SUPERVISOR_TIMEOUT;
    loop {
        if read_receiver_log(out)?.lines().any(|l| l.ends_with(&want)) {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!(
                "receiver.log: no 'applied {epoch}' within {SUPERVISOR_TIMEOUT:?}"
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

pub(crate) fn stop_receiver(recv: &mut Child) -> Result<()> {
    recv.kill()
        .and_then(|()| recv.wait().map(drop))
        .map_err(|e| format!("stop receiver: {e}"))
}

fn file_len(p: &Path) -> Result<u64> {
    Ok(fs::metadata(p)
        .map_err(|e| format!("{}: {e}", p.display()))?
        .len())
}

struct Times {
    /// PoC-A2: the resident standby QEMU started (before the kill).
    resident: Option<u64>,
    /// Ack K, the kill trigger.
    trigger: trigger::Ack,
    /// Planted: the supervisor armed, and its first early release.
    armed: Option<u64>,
    early_release: Option<u64>,
    kill: u64,
    /// The primary's QEMU reaped (`kill_node` returned).
    dead: u64,
    client_next_ack: Option<u64>,
}

/// The `poc` artifact: every stamp of the failover, then the split
/// (`split-*`, ms) of failure to next reply. Pure.
fn render(t: &Times, p: &Promotion, tk: &capture::Takeover) -> String {
    let opt = |v: Option<u64>| v.map_or("none".to_string(), |x| x.to_string());
    let ms = |a: u64, b: Option<u64>| {
        b.map_or("none".to_string(), |b| {
            format!("{:.3}", b.saturating_sub(a) as f64 / 1e6)
        })
    };
    let mut s = format!(
        "bennu-poc 1\n\
         checkpoint-epoch {}\n\
         checkpoint-bytes {}\n\
         resident-standby-start-t {}\n\
         trigger-ack {}\n\
         trigger-ack-t {}\n\
         armed-t {}\n\
         early-release-t {}\n\
         kill-t {}\n\
         dead-t {}\n\
         promote-t {}\n",
        p.epoch,
        p.bytes,
        opt(t.resident),
        t.trigger.seq,
        t.trigger.t,
        opt(t.armed),
        opt(t.early_release),
        t.kill,
        t.dead,
        p.start,
    );
    for (k, v) in &p.prepare {
        let name = k.trim_start_matches("split-").trim_end_matches("-ms");
        s.push_str(&format!("{name}-done-t {v}\n"));
    }
    s.push_str(&format!(
        "incoming-t {}\n\
         loaded-t {}\n\
         resaved-t {}\n\
         cont-t {}\n\
         promoted-t {}\n\
         announce-t {}\n\
         first-frame-t {}\n\
         first-reply-t {}\n\
         client-next-ack-t {}\n\
         takeover-rarp {}\n\
         takeover-rarp-before-reply {}\n\
         takeover-arp-before-reply {}\n\
         takeover-other-before-reply {}\n\
         kill-latency-ms {}\n",
        p.incoming,
        p.loaded,
        p.resaved,
        p.cont,
        p.promoted,
        p.announced,
        opt(tk.first_frame_t),
        opt(tk.first_reply_t),
        opt(t.client_next_ack),
        tk.rarp,
        tk.rarp_before_reply,
        tk.arp_before_reply,
        tk.other_before_reply,
        // Ack K -> the kill's stamp (supervisor killed, links cut). Not
        // part of the failover: it stands in for the failure itself.
        ms(t.trigger.t, Some(t.kill)),
    ));
    // The split, contiguous from the kill to the client's next ack, so its
    // parts add up to failover-ms. kill -> primary reaped (the rig waits
    // for it before promoting; a detecting standby does not, so a
    // detection run starts with split-detect-ms instead); -> the standby
    // ready to load (PoC-A: promote command, QEMU start; PoC-A2: promote
    // command, redo; detection: timeout, redo); -> loaded and paused; ->
    // cont sent; -> first standby frame at the switch; -> the client's
    // next ack (TCP retransmit steps).
    let detected = p
        .prepare
        .first()
        .is_some_and(|(k, _)| *k == "split-detect-ms");
    let mut steps: Vec<(&str, Option<u64>)> = if detected {
        vec![]
    } else {
        vec![("split-kill-ms", Some(t.dead))]
    };
    steps.extend(p.prepare.iter().map(|(k, v)| (*k, Some(*v))));
    steps.extend([
        ("split-load-ms", Some(p.loaded)),
        ("split-dev-resave-ms", Some(p.resaved)),
        ("split-to-cont-ms", Some(p.cont)),
        ("split-first-packet-ms", tk.first_frame_t),
        ("split-next-reply-ms", t.client_next_ack),
    ]);
    let mut from = t.kill;
    for (k, end) in steps {
        s.push_str(&format!("{k} {}\n", ms(from, end)));
        // A missing first frame: the next reply is timed from cont.
        from = end.unwrap_or(from);
    }
    s.push_str(&format!(
        "failover-ms {}\n\
         first-client-frame-after-cont-ms {}\n",
        ms(t.kill, t.client_next_ack),
        // Informational: cont -> first frame to the client (a retransmit
        // or a reply, whichever came first)
        ms(p.cont, tk.first_reply_t),
    ));
    s
}

fn split_lines(text: &str) -> String {
    text.lines()
        .filter(|l| {
            l.starts_with("split-") || l.starts_with("failover-") || l.starts_with("checkpoint-")
        })
        .map(|l| format!("  {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first release of an epoch without an ack before it, from
/// `gate.log`: the record of the planted early release (the supervisor
/// logs a release before running `tc`, so it is there even when the kill
/// came right after).
fn first_early_release(gate_log: &Path) -> Result<Option<u64>> {
    let text = fs::read_to_string(gate_log).map_err(|e| format!("gate.log: {e}"))?;
    let log = GateLog::parse(&text, "gate.log").map_err(|e| e.to_string())?;
    let tl = gate_oracle::timeline(&log)?;
    Ok(tl
        .epochs
        .iter()
        .find(|e| e.ack.is_none())
        .and_then(|e| e.release))
}

/// What the supervisor's PoC-G lines said (`sent <E> inflight <n>`,
/// `planted-release-next <E>`).
#[derive(Debug, Default, PartialEq, Eq)]
struct PipelinedSeen {
    newest_sent: u64,
    max_inflight: u64,
    planted: usize,
}

/// Pure.
fn pipelined_seen(lines: &[String]) -> Result<PipelinedSeen> {
    let mut s = PipelinedSeen::default();
    for l in lines {
        match l.split(' ').collect::<Vec<_>>()[..] {
            ["sent", e, "inflight", n] => {
                let num = |v: &str| {
                    v.parse::<u64>()
                        .map_err(|e| format!("supervisor: '{l}': {e}"))
                };
                s.newest_sent = s.newest_sent.max(num(e)?);
                s.max_inflight = s.max_inflight.max(num(n)?);
            }
            ["planted-release-next", _] => s.planted += 1,
            _ => {}
        }
    }
    Ok(s)
}

/// The epoch of a `stalled <epoch> <sent> <of>` line.
fn stalled_epoch(line: &str) -> Result<u64> {
    line.split(' ')
        .nth(1)
        .and_then(|e| e.parse().ok())
        .ok_or_else(|| format!("supervisor: no epoch in '{line}'"))
}

/// `(epoch, frames)` of a `stalled-epoch <E> frames <n> held-ms <t>` line.
fn stalled_report(line: &str) -> Result<(u64, u64)> {
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["stalled-epoch", e, "frames", n, "held-ms", _] => e
            .parse()
            .ok()
            .zip(n.parse().ok())
            .ok_or_else(|| format!("supervisor: bad numbers in '{line}'")),
        _ => Err(format!("supervisor: not a stalled-epoch line: '{line}'")),
    }
}

/// The stamp ending a supervisor line (`armed <t>`).
fn stamp(line: &str) -> Result<u64> {
    line.rsplit(' ')
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| format!("supervisor: no stamp in '{line}'"))
}

/// What a crash-point journey does besides killing at its point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashMode {
    Clean,
    /// Planted promote-without-redo: the standby activates the newest
    /// committed batch without re-applying its pages. The run ends at the
    /// RAM oracle, which must name a guest address.
    NoRedo,
    /// The point is armed but the client is not released before the kill,
    /// so no cut reaches it: the checker must say INVALID
    /// crash-point-not-reached.
    Unreached,
    /// PoC-F, planted on the standby (`--plant preship-apply-early`):
    /// pre-shipped pages go into the RAM file on arrival. The run ends at
    /// the RAM oracle after redo, which must name a guest address.
    PreshipApplyEarly,
}

/// PoC-F crash journeys: retention of the pre-ship rounds, short so that
/// pages of the walking writer come due within a few rounds of arming.
const CRASH_PRESHIP_TAU_MS: u64 = 20;

const CRASHPOINT_EXPECTED: &str = include_str!("../../../acceptance/crashpoint.expected");
/// Bounds the wait for an armed point to be held: a cut follows the
/// released client's next transaction within milliseconds.
const CRASH_POINT_TIMEOUT: Duration = Duration::from_secs(10);
/// Differing pages the crash-point RAM report lists by address.
const RAM_REPORT_PAGES: usize = 20;

/// Crash-point journeys (`crash-<point>`, acceptance/crashpoint.expected):
/// PoC-C with the cross-check, cut on output (the default), the resident
/// standby. The client holds after ack K; the rig arms the point's hook in
/// the supervisor or the receiver and releases the client, whose next
/// reply triggers the cut that reaches the point and parks there. The rig
/// notes `crash-point <point> epoch <E>` and kills the primary (after-ack
/// K) while it is held. The standby activates a generation (`activated
/// <gen>` in receiver.log), which must be the one the acceptance file
/// names; its RAM right after the redo must equal the supervisor's plain
/// copy of RAM at that cut (`--keep-ram`), and its device state after the
/// load the kept device state of that epoch. Writes `crashpoint`.
pub fn crash_point(
    out: &Path,
    seed: u64,
    scenario: &str,
    point: CrashPoint,
    mode: CrashMode,
) -> Result<()> {
    let case = crashpoint::case(CRASHPOINT_EXPECTED, scenario)?;
    ensure(case.point == point, || {
        format!(
            "{scenario} kills at {}, acceptance/crashpoint.expected says {}",
            point.name(),
            case.point.name()
        )
    })?;
    // A torn guest, or a planted wrong generation, has no deterministic
    // verdict: those runs end at the oracle or the generation check.
    let want =
        if matches!(mode, CrashMode::NoRedo | CrashMode::PreshipApplyEarly) || point.planted() {
            None
        } else {
            Some(journey_case(JOURNEY_EXPECTED, scenario)?)
        };
    let reply_timeout_ms = POSITIVE_REPLY_TIMEOUT_MS;
    let hold = HoldAt::KillAck;
    let sched = journey_setup(out, seed, scenario, reply_timeout_ms, hold)?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let primary_ram = rig.mount_tmpfs("primary-ram")?;
    let standby_ram = rig.mount_tmpfs("standby-ram")?;
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    // PoC-F: the walking writer dirties pages that then stay clean (one
    // write per 5 s lap), so pre-ship rounds have pages to ship while the
    // client holds.
    let preship = point == CrashPoint::MidPreship;
    let knobs = crate::qemu::Knobs {
        writer: preship.then_some(WALK),
        ..crate::qemu::Knobs::default()
    };
    rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&primary_file))?;
    let gate_kind = default_gate(Some("cut-checked"));
    let (install_t, emitter) = install_gate(&mut rig, gate_kind, false)?;
    rig.gate_hand_over()?;
    let manifest = journey_manifest(out, &harness, &sched, &[STANDBY], Some(point.name()))?;
    if sched.repl_netem.delay_us > 0 {
        rig.netem("primary-repl", sched.repl_netem.delay_us)?;
    }
    let resident_t = start_resident(&mut rig, out, &standby_file, knobs)?;
    let side = point.side();
    let mut recv_hook = vec!["--crash-point", point.name()];
    if mode == CrashMode::PreshipApplyEarly {
        recv_hook.extend(["--plant", "preship-apply-early"]);
    }
    let mut recv = start_receiver(
        &mut rig,
        out,
        &standby_ram,
        Some(&standby_file),
        if side == Side::Receiver {
            &recv_hook
        } else {
            &[]
        },
    )?;
    let preship_arg = preship.then(|| preship_arg(CRASH_PRESHIP_TAU_MS));
    let (keep_dir, ram_dir) = (primary_ram.join("dev"), primary_ram.join("ram"));
    let sup_args = SupArgs {
        ram: Some(&primary_file),
        capture: Some("cut-checked"),
        plant: None,
        // output, pinned: releasing the client produces the cut, and no
        // cut comes while it is quiet (output-bg would cut it there).
        policy: Some("output"),
        gate: Some(gate_kind.word()),
        epochs: None,
        reference: None,
        victim: None,
        keep_dev: Some(&keep_dir),
        keep_ram: Some(&ram_dir),
        crash_point: (side == Side::Supervisor).then_some(point.name()),
        heartbeat: false,
        fuse: true,
        frames: false,
        pages: None,
        inflight: None,
        period_ms: None,
        preship: preship_arg.as_deref(),
        live_seed: None,
        swapped: None,
        seed_base: None,
        unprotected_after: None,
        background_ms: None,
    };
    let mut sup = start_supervisor(&mut rig, out, &primary_ram, &sup_args)?;
    let first = sup.wait_line("ready", SUPERVISOR_TIMEOUT)?;
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "seed {seed}, {scenario}: crash point {}, supervisor policy output, first checkpoint \
             stored: {first}",
            point.name(),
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
    let trigger = match wait_kill_ack(&mut rig, &mut client, out, &sched) {
        Ok(a) => a,
        Err(e) => return Err(sup.explain(e)),
    };
    // The client holds after ack K: the guest is quiet and nothing is cut.
    let armed_t = match side {
        Side::Supervisor => sup.arm(crashpoint::ARM)?,
        Side::Receiver => arm_receiver(&mut recv, out, crashpoint::ARM)?,
    };
    // Released after promotion instead: no point a cut reaches, and
    // mid-preship needs the guest quiet (a released client cuts every
    // epoch within a round or two, so nothing would come due).
    let release_late = mode == CrashMode::Unreached || preship;
    if !release_late {
        write_new(&release, "released\n")?;
    }
    let held = match side {
        Side::Supervisor => match sup.wait_line("held", CRASH_POINT_TIMEOUT) {
            Ok(l) => Some(crashpoint::parse_held(&l)?),
            Err(e) if sup.child.try_wait().map_err(|e| e.to_string())?.is_some() => {
                return Err(e);
            }
            Err(_) => None,
        },
        Side::Receiver => receiver_held(out, CRASH_POINT_TIMEOUT)?,
    };
    if let Some(h) = &held {
        ensure(h.point == point, || {
            format!("armed {}, held {}", point.name(), h.point.name())
        })?;
        rig.event(|t| RigEvent::Note {
            t,
            text: format!("crash-point {} epoch {}", point.name(), h.epoch),
        })?;
        say(&format!(
            "{scenario}: {} held in the cut of epoch {} (parent {}); killing the primary now",
            point.name(),
            h.epoch,
            h.parent
        ));
    } else {
        say(&format!(
            "{scenario}: {} not held within {CRASH_POINT_TIMEOUT:?} of arming; killing the \
             primary anyway",
            point.name()
        ));
    }
    if let Some(h) = held.as_ref().filter(|h| h.point.acked_when_held()) {
        // The ACK of E left before the point: let the supervisor finish
        // releasing E, or the kill can cut a release gate.log already
        // claims (a missing-frame the rig made, not the system).
        wait_released(out, h.epoch, CRASH_POINT_TIMEOUT)?;
    }
    sup.kill()?;
    let kill_t = rig.kill_node(PRIMARY, Some(trigger.seq))?;
    let dead_t = now_ns();
    note_kill_latency(&mut rig, trigger, kill_t)?;
    let expected = held.as_ref().and_then(|h| case.generation.epoch(h));
    let reference = |e: u64| ram_dir.join(format!("{e}.ram"));
    let receiver_log = out.join("receiver.log");
    if point.planted() {
        // The ACK left before the redo record: what the standby activates
        // is all this run judges (and the gate, by the standby's stamps).
        stop_receiver(&mut recv)?;
        let (activated, _) = receiver::activate(&standby_ram, &standby_file, &receiver_log, true)?;
        let e = expected.ok_or_else(|| format!("plant void: {} was never held", point.name()))?;
        let outcome = if activated == e {
            "whole"
        } else {
            "wrong-generation"
        };
        write_crash_report(
            out,
            scenario,
            point,
            held.as_ref(),
            expected,
            Some(activated),
            None,
            "not compared (planted: the run ends at the generation check)",
            outcome,
        )?;
        rig.stop_captures()?;
        let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
        expect_gate(scenario, &gate_text, gate_exit)?;
        ensure(outcome == case.outcome, || {
            format!(
                "{scenario}: outcome {outcome} (activated {activated}, expected {e}), \
                 acceptance/crashpoint.expected wants {}",
                case.outcome
            )
        })?;
        say(&format!(
            "{scenario}: acked {e} before its redo record; the standby activated {activated}: \
             outcome {outcome}, as acceptance/crashpoint.expected wants"
        ));
        return Ok(());
    }
    if matches!(mode, CrashMode::NoRedo | CrashMode::PreshipApplyEarly) {
        stop_receiver(&mut recv)?;
        let redo = mode == CrashMode::PreshipApplyEarly;
        let (activated, _) = receiver::activate(&standby_ram, &standby_file, &receiver_log, redo)?;
        let e = expected
            .ok_or_else(|| format!("plant void: the {} point was never held", point.name()))?;
        let diff = ram_compare(&reference(e), &standby_file)?;
        let outcome = if activated == e && !diff.is_empty() {
            "torn"
        } else if activated == e {
            "whole"
        } else {
            "wrong-generation"
        };
        write_crash_report(
            out,
            scenario,
            point,
            held.as_ref(),
            expected,
            Some(activated),
            Some(&diff),
            "not compared (planted: the run ends at the RAM oracle)",
            outcome,
        )?;
        rig.stop_captures()?;
        let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
        expect_gate(scenario, &gate_text, gate_exit)?;
        ensure(outcome == case.outcome, || {
            format!(
                "{scenario}: outcome {outcome} (activated {activated}, expected {e}), \
                 acceptance/crashpoint.expected wants {}",
                case.outcome
            )
        })?;
        say(&format!(
            "{scenario}: activated {activated}; the RAM oracle names {} page(s), first {:#x}",
            diff.len(),
            diff[0].gpa
        ));
        return Ok(());
    }
    let snapshot = standby_ram.join("promoted.ram");
    let p = promote_resident(
        &mut rig,
        &mut recv,
        &standby_ram,
        &standby_file,
        true,
        &receiver_log,
        Some(&snapshot),
        true,
    )?;
    if release_late {
        write_new(&release, "released\n")?;
    }
    ensure(resident_t < kill_t, || {
        format!("resident standby started at {resident_t}, not before the kill at {kill_t}")
    })?;
    let status = client.wait().map_err(|e| format!("client wait: {e}"))?;
    say(&format!(
        "{scenario}: seed {seed}: killed after ack {} of {}, {STANDBY} activated {}; client \
         {status}",
        trigger.seq, sched.transactions, p.epoch
    ));
    query_node(&mut rig, &harness, out, STANDBY, None)?;
    let seen = rig.stop_captures()?;
    rig.write_guest_frames(&seen, &[PRIMARY, STANDBY])?;
    let tk = capture::takeover(&seen, GUEST_MAC, CLIENT_IP, STANDBY, kill_t);
    let client_ack = trigger::scan(&read(out, "client.log")?)
        .acks
        .iter()
        .find(|a| a.t > kill_t)
        .map(|a| a.t);
    let times = Times {
        resident: Some(resident_t),
        trigger,
        armed: Some(armed_t),
        early_release: None,
        kill: kill_t,
        dead: dead_t,
        client_next_ack: client_ack,
    };
    let text = render(&times, &p, &tk);
    write_new(&out.join("poc"), &text)?;
    say(&format!(
        "{scenario}: failover split\n{}",
        split_lines(&text)
    ));
    let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
    single_emitter(&seen)?;
    expect_gate(scenario, &gate_text, gate_exit)?;
    // The whole generation: activated, RAM and device state of that cut.
    let outcome = match expected {
        None => {
            write_crash_report(
                out,
                scenario,
                point,
                None,
                None,
                Some(p.epoch),
                None,
                "not compared (point not reached)",
                "not-reached",
            )?;
            "not-reached"
        }
        Some(e) => {
            let diff = ram_compare(&reference(e), &snapshot)?;
            let dev = promoted_dev_check(
                out,
                scenario,
                &keep_dir.join(format!("{e}.dev")),
                p.resave.as_deref(),
                DevWant::Equal,
            );
            let dev_text = match &dev {
                Ok(()) => "equal".to_string(),
                Err(err) => err.replace('\n', "; "),
            };
            let outcome = if p.epoch == e && diff.is_empty() && dev.is_ok() {
                "whole"
            } else if p.epoch != e {
                "wrong-generation"
            } else {
                "torn"
            };
            write_crash_report(
                out,
                scenario,
                point,
                held.as_ref(),
                expected,
                Some(p.epoch),
                Some(&diff),
                &dev_text,
                outcome,
            )?;
            outcome
        }
    };
    judge_journey(
        out,
        &harness,
        want.as_ref().expect("clean runs have a verdict"),
        true,
    )?;
    ensure(outcome == case.outcome, || {
        format!(
            "{scenario}: outcome {outcome}, acceptance/crashpoint.expected wants {}:\n{}",
            case.outcome,
            fs::read_to_string(out.join("crashpoint")).unwrap_or_default()
        )
    })?;
    say(&format!(
        "{scenario}: activated {} as expected, outcome {outcome}, as acceptance/crashpoint.expected wants",
        p.epoch
    ));
    Ok(())
}

/// Wait until `supervisor.log` holds the record of `epoch`, which the
/// supervisor writes once the gate's release of it returned.
pub(crate) fn wait_released(out: &Path, epoch: u64, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let log = read(out, "supervisor.log")?;
        let done = log
            .lines()
            .filter(|l| l.starts_with("epoch "))
            .filter_map(|l| EpochRecord::parse(l).ok())
            .any(|r| r.epoch == epoch);
        if done {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!(
                "the supervisor did not release epoch {epoch} within {timeout:?} of its ack"
            ));
        }
        thread::sleep(POLL);
    }
}

/// The receiver's `held` line in receiver.log, waiting up to `timeout`.
fn receiver_held(out: &Path, timeout: Duration) -> Result<Option<crashpoint::Held>> {
    let deadline = Instant::now() + timeout;
    loop {
        let log = read(out, "receiver.log")?;
        if let Some(l) = log.lines().find_map(|l| {
            l.split_once(' ')
                .map(|(_, r)| r)
                .filter(|r| r.starts_with("held "))
        }) {
            return crashpoint::parse_held(l).map(Some);
        }
        if Instant::now() > deadline {
            return Ok(None);
        }
        thread::sleep(POLL);
    }
}

/// RAM oracle of a crash point: the kept copy of the expected cut against
/// the standby's RAM.
fn ram_compare(reference: &Path, standby: &Path) -> Result<Vec<oracle::PageDiff>> {
    let r = |p: &Path| fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    oracle::ram_diff(&r(reference)?, &r(standby)?)
}

/// The `crashpoint` report; its `summary` line is what the sweep tabulates.
#[allow(clippy::too_many_arguments)]
fn write_crash_report(
    out: &Path,
    scenario: &str,
    point: CrashPoint,
    held: Option<&crashpoint::Held>,
    expected: Option<u64>,
    activated: Option<u64>,
    ram: Option<&[oracle::PageDiff]>,
    dev: &str,
    outcome: &str,
) -> Result<()> {
    let opt = |v: Option<u64>| v.map_or("none".to_string(), |x| x.to_string());
    let text = format!(
        "bennu-crashpoint 1\npoint {}\nheld-epoch {}\nheld-parent {}\nexpected {}\nactivated {}\n\
         # RAM: the supervisor's copy at the expected cut vs the standby after redo\n{}\
         device-state {dev}\noutcome {outcome}\n\
         summary {scenario} {} expected {} activated {} outcome {outcome}\n",
        point.name(),
        opt(held.map(|h| h.epoch)),
        opt(held.map(|h| h.parent)),
        opt(expected),
        opt(activated),
        ram.map_or("ram not compared\n".to_string(), |r| oracle::render_ram(
            r,
            RAM_REPORT_PAGES
        )),
        point.name(),
        opt(expected),
        opt(activated),
    );
    write_new(&out.join("crashpoint"), &text)?;
    say(&format!(
        "{scenario}: {}",
        text.lines().last().unwrap_or_default()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_report_reads_the_supervisor_lines() {
        let lines: Vec<String> = [
            "ready 1",
            "victim-shipped 1",
            "planted-fail 3",
            "missed-page 0x1000",
            "missed-page 0x2000",
            "victim-shipped 3",
            "done 10",
        ]
        .map(String::from)
        .to_vec();
        let r = TrackReport::parse(&lines);
        assert_eq!(r.planted_fail, Some(3));
        assert_eq!(r.victim_shipped, [1, 3]);
        assert_eq!(r.missed, ["0x1000", "0x2000"]);
        assert_eq!(r.stalled, None);
        let s = TrackReport::parse(&["stalled-epoch 4 frames 2 held-ms 1000".to_string()]);
        assert_eq!(s.stalled.as_deref(), Some("4 frames 2 held-ms 1000"));
    }

    fn value(text: &str, key: &str) -> f64 {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(' '))
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("no number for {key} in\n{text}"))
    }

    /// The split is contiguous from the kill to the client's next ack:
    /// its parts add up to failover-ms, so none is double counted or lost.
    #[test]
    fn failover_split_adds_up() {
        let ms = 1_000_000;
        let t = Times {
            resident: None,
            trigger: trigger::Ack { t: 0, seq: 12 },
            armed: None,
            early_release: None,
            kill: 30 * ms,
            dead: 60 * ms,
            client_next_ack: Some(1900 * ms),
        };
        let p = Promotion {
            epoch: 16,
            bytes: 22_000_000,
            start: 60 * ms,
            prepare: vec![
                ("split-promote-cmd-ms", 61 * ms),
                ("split-qemu-start-ms", 1061 * ms),
            ],
            incoming: 1062 * ms,
            loaded: 1112 * ms,
            loaded_file: PathBuf::new(),
            resave: None,
            resaved: 1112 * ms,
            cont: 1113 * ms,
            promoted: 1114 * ms,
            announced: 1115 * ms,
        };
        let tk = capture::Takeover {
            first_frame_t: Some(1116 * ms),
            first_reply_t: Some(1500 * ms),
            ..capture::Takeover::default()
        };
        let text = render(&t, &p, &tk);
        let parts: f64 = [
            "split-kill-ms",
            "split-promote-cmd-ms",
            "split-qemu-start-ms",
            "split-load-ms",
            "split-dev-resave-ms",
            "split-to-cont-ms",
            "split-first-packet-ms",
            "split-next-reply-ms",
        ]
        .iter()
        .map(|k| value(&text, k))
        .sum();
        assert!((parts - value(&text, "failover-ms")).abs() < 1e-6, "{text}");
        assert_eq!(value(&text, "failover-ms"), 1870.0);
        assert_eq!(value(&text, "kill-latency-ms"), 30.0);
        assert_eq!(value(&text, "split-qemu-start-ms"), 1000.0);
    }

    /// PoC-A2: the redo replaces QEMU's start; the split still adds up.
    #[test]
    fn resident_failover_split_adds_up() {
        let ms = 1_000_000;
        let t = Times {
            resident: Some(ms),
            trigger: trigger::Ack { t: 0, seq: 12 },
            armed: None,
            early_release: None,
            kill: 30 * ms,
            dead: 60 * ms,
            client_next_ack: Some(400 * ms),
        };
        let p = Promotion {
            epoch: 16,
            bytes: 500_000,
            start: 61 * ms,
            prepare: vec![
                ("split-promote-cmd-ms", 61 * ms),
                ("split-redo-ms", 63 * ms),
            ],
            incoming: 63 * ms,
            loaded: 80 * ms,
            loaded_file: PathBuf::new(),
            resave: None,
            resaved: 80 * ms,
            cont: 81 * ms,
            promoted: 82 * ms,
            announced: 83 * ms,
        };
        let tk = capture::Takeover {
            first_frame_t: Some(90 * ms),
            ..capture::Takeover::default()
        };
        let text = render(&t, &p, &tk);
        let parts: f64 = text
            .lines()
            .filter(|l| l.starts_with("split-"))
            .map(|l| l.split(' ').nth(1).unwrap().parse::<f64>().unwrap())
            .sum();
        assert_eq!(value(&text, "failover-ms"), 370.0);
        assert!((parts - 370.0).abs() < 1e-6, "{text}");
        assert_eq!(value(&text, "split-redo-ms"), 2.0);
        assert!(!text.contains("split-qemu-start-ms"), "{text}");
        assert_eq!(value(&text, "resident-standby-start-t"), 1e6);
    }

    #[test]
    fn oracle_outcomes_name_the_dropped_page_only() {
        let page = |gpa| oracle::PageDiff { gpa, first_byte: 0 };
        assert_eq!(ram_outcome(&[], None), "equal");
        assert_eq!(
            ram_outcome(&[page(0x19b_8000)], Some("0x19b8000")),
            "names-dropped-page"
        );
        assert_eq!(
            ram_outcome(&[page(0x1000)], Some("0x19b8000")),
            "differs-1-pages"
        );
        assert_eq!(
            ram_outcome(&[page(0x1000), page(0x19b_8000)], Some("0x19b8000")),
            "differs-2-pages"
        );
        assert_eq!(ram_outcome(&[page(0x1000)], None), "differs-1-pages");
    }

    #[test]
    fn a_skipped_seed_pass_is_named_only_by_its_own_pages() {
        let page = |gpa| oracle::PageDiff { gpa, first_byte: 0 };
        let skipped = [1, 0x153, 0x2a0];
        let mib128 = 128 << 20;
        assert_eq!(skipped_outcome(&[], &skipped, mib128), "equal");
        assert_eq!(
            skipped_outcome(&[page(0x153000), page(0x2a0000)], &skipped, mib128),
            "names-skipped-pass"
        );
        assert_eq!(
            skipped_outcome(&[page(0x153000), page(0x2000)], &skipped, mib128),
            "differs-2-pages"
        );
        // Above 2 GiB of an 8 GiB guest, page index and address part.
        let gib8 = 8 << 30;
        let high = oracle::gpa(0x8000_0000 + 0x153000, gib8).unwrap();
        assert_eq!(high, 0x1_0015_3000);
        let skipped_high = [(0x8000_0000 + 0x153000) / 4096];
        assert_eq!(
            skipped_outcome(&[page(high)], &skipped_high, gib8),
            "names-skipped-pass"
        );
    }

    #[test]
    fn oracle_expectations_cover_both_scenarios() {
        assert_eq!(
            oracle_case(ORACLE_EXPECTED, "poc-a2-oracle").unwrap(),
            "equal"
        );
        assert_eq!(
            oracle_case(ORACLE_EXPECTED, "poc-a2-drop-page").unwrap(),
            "names-dropped-page"
        );
        assert!(oracle_case("x equal\nx equal\n", "x").is_err());
        assert!(oracle_case("# x equal\n", "x").is_err());
    }

    #[test]
    fn measure_names_parse() {
        assert_eq!(
            parse_measure("measure-output-txn").unwrap(),
            ("output", Workload::Txn, GateKind::Queue)
        );
        assert_eq!(
            parse_measure("measure-periodic-writer-tc").unwrap(),
            ("periodic", Workload::Writer, GateKind::Tc)
        );
        assert_eq!(
            parse_measure("measure-output-writer-plug").unwrap(),
            ("output", Workload::Writer, GateKind::Netlink)
        );
        // The throughput benchmarks, under the default policy.
        assert_eq!(
            parse_measure("measure-bg-mem512-m1024").unwrap(),
            (
                "output-bg",
                Workload::Bench {
                    bench: crate::qemu::Bench::Mem { mib: 512 },
                    ram_mib: 1024,
                    word: "mem512-m1024"
                },
                GateKind::Queue
            )
        );
        assert!(matches!(
            parse_measure("measure-periodic-cpu").unwrap().1,
            Workload::Bench {
                bench: crate::qemu::Bench::Cpu,
                ram_mib: crate::qemu::RAM_MIB,
                ..
            }
        ));
        for bad in [
            "measure-bg-mem0",
            "measure-bg-cpu-m0",
            "measure-bg-cpu-x",
            "measure-bg-cpu-m1-m2",
        ] {
            assert!(parse_measure(bad).is_err(), "{bad}");
        }
        assert!(parse_measure("measure-often-txn").is_err());
        assert!(parse_measure("measure-output-busy").is_err());
        assert!(parse_measure("measure-output").is_err());
        assert!(parse_measure("poc-c").is_err());
    }

    #[test]
    fn taildrop_accounting_reads_the_gate_files() {
        let v =
            "bennu-gate-verdict 1\nverdict FAIL\ncommitted 3\nemitted 10\nat-switch 6\nheld 1\n";
        assert_eq!(missing_frames(v), Ok(3));
        assert!(missing_frames("emitted 1\nat-switch 2\nheld 0\n").is_err());
        assert!(missing_frames("emitted 1\n").is_err());
        let frames = "bennu-gate-frames 1\nclock realtime\n\
                      5 emit aa ipv4 tcp 10.0.0.100 > 10.0.0.1\n\
                      10 emit bb ipv4 tcp 10.0.0.100 > 10.0.0.1\n\
                      11 emit cc ipv4 udp 10.0.0.100 > 10.0.0.255\n\
                      12 emit dd ipv4 tcp 10.0.0.100 > 10.0.0.1\n\
                      20 switch dd ipv4 tcp 10.0.0.100 > 10.0.0.1\n";
        // aa is before the stall, cc is UDP: only bb counts.
        assert_eq!(dropped_tcp(frames, 10, 100), 1);
        assert_eq!(dropped_tcp(frames, 0, 10), 1);
        assert_eq!(dropped_tcp(frames, 0, 100), 2);
    }

    #[test]
    fn eval_names() {
        let s = parse_eval("eval-unfused-kv").unwrap();
        assert!(s.unfused && s.policy.is_none() && s.knobs.kv == Some(KV));
        assert_eq!(s.eval, Some(("unfused", "kv")));
        let s = parse_eval("eval-periodic-writer").unwrap();
        assert!(!s.unfused && s.policy == Some("periodic") && s.knobs.writer == Some(WRITER));
        let s = parse_eval("eval-fused-txn").unwrap();
        assert_eq!(s.knobs, crate::qemu::Knobs::default());
        assert_eq!(s.kill_after_ack, Some(EVAL_KILL_ACK));
        let s = parse_eval("eval-pocj-kv-rto5").unwrap();
        assert_eq!(s.eval, Some(("pocj-rto5", "kv")));
        assert_eq!(s.client_rto_min_ms, Some(5));
        assert_eq!(s.isolate, Some(crate::fence::Journal::On));
        let s = parse_eval("eval-fused-txn-rto5").unwrap();
        assert_eq!((s.eval, s.isolate), (Some(("fused-rto5", "txn")), None));
        let s = parse_eval("eval-xlz4-kv").unwrap();
        assert_eq!(
            (s.eval, s.pages, s.unfused),
            (Some(("xlz4", "kv")), Some("xlz4"), false)
        );
        assert_eq!(parse_eval("eval-fused-kv").unwrap().pages, None);
        // The throughput benchmarks.
        let s = parse_eval("eval-periodic-mem512-m1024-a20").unwrap();
        assert_eq!(s.eval, Some(("periodic m1024 v1", "mem512")));
        assert_eq!(s.knobs.bench, Some(crate::qemu::Bench::Mem { mib: 512 }));
        assert_eq!(s.kill_after_ack, Some(20));
        assert_eq!(
            parse_eval("eval-fused-cpu").unwrap().knobs.bench,
            Some(crate::qemu::Bench::Cpu)
        );
        assert!(parse_eval("eval-fused-mem0").is_err());
        assert!(parse_eval("eval-zlz4-kv-rto5").is_err());
        // Shaped links, pages on the PoC-J path, K in flight.
        let s = parse_eval("eval-pocj-kv-xlz4-1g5-k2").unwrap();
        assert_eq!(s.eval, Some(("pocj xlz4 k2", "kv")));
        assert_eq!((s.pages, s.inflight), (Some("xlz4"), Some(2)));
        let l = s.link.unwrap();
        assert_eq!((l.delay_us, l.rate_mbit), (2500, Some(1000)));
        assert_eq!(l.label(), "1000mbit rtt 5ms");
        let s = parse_eval("eval-pocj-txn-1g").unwrap();
        assert_eq!(s.eval, Some(("pocj", "txn")));
        assert_eq!(s.link.unwrap().delay_us, 0);
        assert_eq!(
            parse_eval("eval-fused-kv-xlz4").unwrap().eval,
            Some(("xlz4", "kv"))
        );
        assert_eq!(parse_eval("eval-pocj-kv").unwrap().link, None);
        // TASK-0141: the tunnel, named in the candidate column, once.
        let wg = parse_eval("eval-pocj-kv-wg").unwrap();
        assert!(wg.wg && wg.isolate.is_some() && wg.eval.unwrap().0 == "pocj wg");
        assert!(!parse_eval("eval-pocj-kv").unwrap().wg);
        assert!(parse_eval("eval-fused-kv-wg-wg").is_err());
        let s = parse_eval("eval-fused-kv-m8192-ls2").unwrap();
        assert_eq!(
            (s.eval, s.live_seed),
            (Some(("fused m8192 v1 ls2", "kv")), Some(2))
        );
        assert_eq!(parse_eval("eval-fused-kv").unwrap().live_seed, None);
        assert!(parse_eval("eval-fused-kv-ls0").is_err());
        assert!(parse_eval("eval-fused-kv-ls1-ls2").is_err());
        for bad in [
            "eval-fused",
            "eval-often-txn",
            "eval-fused-busy",
            "poc-c",
            "eval-pocj-txn-rto6",
            "eval-pocj-txn-1g5-1g20",
            "eval-pocj-txn-k0",
            "eval-pocj-txn-kx",
            "eval-xlz4-txn-xlz4",
            "eval-pocj-txn-2g",
            "eval-fused-kv-tau10-tau20",
            "eval-fused-kv-b0",
        ] {
            assert!(parse_eval(bad).is_err(), "{bad}");
        }
        // Scale sweep: RAM, vCPUs, the dirty ring; `1g` stays the link.
        let s = parse_eval("eval-fused-kv-m8192-v4-ring-1g").unwrap();
        assert_eq!(
            s.knobs.machine,
            crate::qemu::Machine {
                ram_mib: 8192,
                vcpus: 4,
                dirty_ring: Some(DIRTY_RING)
            }
        );
        assert_eq!(s.eval.unwrap().0, "fused m8192 v4 ring");
        assert!(s.link.is_some());
        assert_eq!(
            parse_eval("eval-fused-kv-v2").unwrap().eval.unwrap().0,
            "fused m128 v2"
        );
        assert_eq!(
            parse_eval("eval-fused-kv").unwrap().knobs.machine,
            Default::default()
        );
        for bad in [
            "eval-fused-kv-m0",
            "eval-fused-kv-v2-v4",
            "eval-fused-kv-ring-ring",
        ] {
            assert!(parse_eval(bad).is_err(), "{bad}");
        }
        let m = parse_scale_oracle("scale-oracle-m8192-v4-ring").unwrap();
        assert_eq!(
            (m.ram_mib, m.vcpus, m.dirty_ring),
            (8192, 4, Some(DIRTY_RING))
        );
        assert_eq!(
            parse_scale_oracle("scale-oracle-m128-v1")
                .unwrap()
                .dirty_ring,
            None
        );
        for bad in [
            "scale-oracle-v4",
            "scale-oracle-m1-v1-x",
            "scale-oracle-m1-v0",
        ] {
            assert!(parse_scale_oracle(bad).is_err(), "{bad}");
        }
        // PoC-F: retention and background interval.
        let s = parse_eval("eval-fused-kv-1g-tau100-b10").unwrap();
        assert_eq!(
            (s.eval, s.tau_ms, s.background_ms),
            (Some(("fused tau100 b10", "kv")), Some(100), Some(10_000))
        );
        assert_eq!(preship_arg(100), "50,2");
        assert_eq!(preship_arg(1), "1,2");
    }

    #[test]
    fn parses_silence_names() {
        let s = parse_silence("silence-plain-walk-16s").unwrap();
        assert_eq!(
            (s.policy, s.writer, s.writer_word, s.silence, s.plant),
            ("output", Some(WALK), "walk", Duration::from_secs(16), None)
        );
        let s = parse_silence("silence-bg-none-4s-early-release").unwrap();
        assert_eq!(
            (s.policy, s.writer, s.plant),
            ("output-bg", None, Some(MeasurePlant::EarlyRelease))
        );
        assert_eq!(
            parse_silence("silence-bg-none-2s-release-ahead")
                .unwrap()
                .plant,
            Some(MeasurePlant::ReleaseAhead)
        );
        assert_eq!(
            parse_silence("silence-bg-set-1s").unwrap().writer,
            Some(WRITER)
        );
        for bad in [
            "silence-plain-walk",
            "silence-often-walk-4s",
            "silence-plain-busy-4s",
            "silence-plain-walk-0s",
            "silence-plain-walk-60s",
            "silence-plain-walk-4",
            "silence-plain-walk-4s-x",
            "measure-output-txn",
        ] {
            assert!(parse_silence(bad).is_err(), "{bad}");
        }
        assert!(parse_silence("silence-plain-walk-59s").is_ok());
        let s = parse_silence("silence-bg-kv-16s-1g-b10-tau50-checked").unwrap();
        assert_eq!(
            (s.writer_word, s.kv, s.tau_ms, s.background_ms, s.checked),
            ("kv", Some(KV), Some(50), Some(10_000), true)
        );
        assert_eq!(s.variant(), "1000mbit_rtt_0ms,b10,tau50,checked");
        assert_eq!(parse_silence("silence-bg-walk-4s").unwrap().variant(), "-");
        assert!(parse_silence("silence-plain-walk-4s-b10").is_err());
    }

    #[test]
    fn pipelined_lines_parse() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let s = pipelined_seen(&l(&[
            "sent 5 inflight 1",
            "victim-shipped 5",
            "sent 6 inflight 2",
            "planted-release-next 6",
            "sent 7 inflight 1",
        ]))
        .unwrap();
        assert_eq!(
            s,
            PipelinedSeen {
                newest_sent: 7,
                max_inflight: 2,
                planted: 1
            }
        );
        assert!(pipelined_seen(&l(&["sent x inflight 1"])).is_err());
    }

    #[test]
    fn stalled_epoch_lines_parse() {
        assert_eq!(
            stalled_report("stalled-epoch 17 frames 2 held-ms 1000").unwrap(),
            (17, 2)
        );
        assert!(stalled_report("stalled 17 2 of 4").is_err());
        assert!(stalled_report("stalled-epoch x frames 2 held-ms 1").is_err());
    }

    #[test]
    fn supervisor_stamps_parse() {
        assert_eq!(stamp("armed 17").unwrap(), 17);
        assert_eq!(stamp("x 4 99").unwrap(), 99);
        assert!(stamp("armed").is_err());
    }

    #[test]
    fn a_detection_promotes_through_the_grant_and_commits_nothing_after() {
        let rig =
            "bennu-rig-log 3\n10 kill primary after-ack 5\n30 note fence-after-kill primary\n";
        let good = "5 committed 3 pages 1\n20 detected last-heartbeat 9\n31 granted 2 by w\n\
                    40 self-promoted 3 bytes 1\n";
        assert!(granted_before_promoted(good, rig, 45).is_ok());
        let e = granted_before_promoted(good, rig, 29).unwrap_err();
        assert!(e.contains("fence at 30, RARP at 29"), "{e}");
        let acked_late = good.replace("40 self", "35 committed 4 pages 1\n40 self");
        let e = granted_before_promoted(&acked_late, rig, 45).unwrap_err();
        assert!(e.contains("committed after the detection at 20"), "{e}");
        let ungranted = "20 detected last-heartbeat 9\n40 self-promoted 3\n50 granted 2 by w\n";
        let e = granted_before_promoted(ungranted, rig, 45).unwrap_err();
        assert!(e.contains("before the grant at 50"), "{e}");
        let no_fence = "bennu-rig-log 3\n10 kill primary after-ack 5\n";
        assert!(granted_before_promoted(good, no_fence, 45).is_err());
    }
}

/// TASK-0152, TASK-0180: whether seed pass 1 held QEMU's main loop, from
/// the longest wait of the echoes in flight during its command. Held
/// whole, its dirty sync (mostly `KVM_CLEAR_DIRTY_LOG` of every page)
/// makes an echo sent in it wait most of `sync_us`, and a walk on the
/// main loop longer still; with the clear in chunks and the walk on a
/// worker, the waits are host jitter. Measured at 8 GiB: held, 0.65-0.93
/// of the sync (load 4-65); in chunks 0.11-0.21 (load 3-88). Half the
/// sync separates the two. Pure.
pub(crate) fn pass1_held_main_loop(window_rtt_ms: f64, sync_us: u64) -> bool {
    window_rtt_ms * 1000.0 >= sync_us as f64 / 2.0
}

/// `seed-pass-hold`: the 8 GiB live-seed cell, then
/// [`pass1_held_main_loop`] on the seed pings in flight during seed
/// pass 1's command (`t` to `t` + `qmp-us` of its `seed-pass 1` line).
pub fn seed_pass_hold(out: &Path, seed: u64) -> Result<()> {
    eval(out, seed, "eval-fused-kv-m8192-ls2")?;
    let log = read(out, "supervisor.log")?;
    let pass1 = log
        .lines()
        .find(|l| l.starts_with("seed-pass 1 "))
        .ok_or("supervisor.log: no seed-pass 1 line")?;
    let field = |k: &str| -> Result<u64> {
        let w: Vec<&str> = pass1.split(' ').collect();
        w.windows(2)
            .find(|p| p[0] == k)
            .and_then(|p| p[1].parse().ok())
            .ok_or_else(|| format!("seed-pass 1: no {k} in '{pass1}'"))
    };
    let (t, sync, scan, qmp) = (
        field("t")?,
        field("sync-us")?,
        field("scan-us")?,
        field("qmp-us")?,
    );
    let rtt_us = crate::pinger::longest_within(&read(out, "seed-pings")?, t, t + qmp * 1000)?;
    let rtt = rtt_us as f64 / 1000.0;
    let msg = format!(
        "longest echo wait in seed pass 1 {rtt:.1} ms; its sync {} ms, walk {} ms",
        sync / 1000,
        scan / 1000
    );
    ensure(rtt_us > 0, || {
        format!("no echo in flight during seed pass 1: {msg}")
    })?;
    ensure(!pass1_held_main_loop(rtt, sync), || {
        format!("seed pass 1 held the main loop: {msg}")
    })?;
    say(&format!(
        "seed-pass-hold: seed pass 1 ran beside the main loop: {msg}"
    ));
    Ok(())
}

/// `witness-flap-heals` (TASK-0175): every ack waits past the holder
/// timeout (replication round trip 60 ms), so the primary reads the lease
/// before each release, and its witness link is cut on ack 1 with the
/// restore drawn on ack 3. The reply after the cut is held until the
/// witness answers again; a restore that waited for ack 3 would wait
/// forever (the client times out). Passes when the flap healed on time
/// before ack 3, a lease read failed in the flap, and the run passed.
pub fn witness_flap_heals(out: &Path, seed: u64) -> Result<()> {
    let ship = Ship {
        kill_after_ack: Some(20),
        witness_flap: Some((1, 3)),
        ..parse_eval("eval-fused-kv-1g60")?
    };
    run_with(
        out,
        seed,
        "witness-flap-heals",
        "poc-c-production",
        Mode::Production { fail_fused: false },
        Variant::C { cross_check: false },
        ship,
    )?;
    let stamp = |text: &str, pick: &dyn Fn(&str) -> bool| -> Option<u64> {
        text.lines()
            .find(|l| pick(l))
            .and_then(|l| l.split(' ').next()?.parse().ok())
    };
    let (rig, client, sup) = (
        read(out, "rig.log")?,
        read(out, "client.log")?,
        read(out, "supervisor.log")?,
    );
    let up = stamp(&rig, &|l| l.ends_with(" link-up primary-wit"))
        .ok_or("rig.log: no link-up primary-wit")?;
    let ack3 = stamp(&client, &|l| {
        l.split(' ').nth(1) == Some("ack") && l.split(' ').nth(2) == Some("3")
    })
    .ok_or("client.log: no ack 3")?;
    ensure(up < ack3, || {
        format!(
            "primary-wit came up at {up}, after ack 3 at {ack3}: healed on its ack, not on time"
        )
    })?;
    let failed = stamp(&sup, &|l| l.contains(" lease-failed "))
        .ok_or("supervisor.log: no lease-failed: no release waited on the cut witness")?;
    say(&format!(
        "witness-flap-heals: a release waited on the cut witness (lease-failed at {failed}); primary-wit healed on time {} ms before ack 3",
        (ack3 - up) / 1_000_000
    ));
    Ok(())
}
#[cfg(test)]
mod seed_pass_hold_tests {
    use super::pass1_held_main_loop;

    #[test]
    fn measured_runs_split_by_the_rule() {
        // 8 GiB (longest wait in pass 1 ms, sync us): the walk on the main
        // loop (TASK-0152 before), then the sync whole (TASK-0180 before) ...
        for (rtt, sync) in [
            (126.0, 36021),
            (54.9, 15554),
            (60.0, 19820),
            (26.8, 35783),
            (32.7, 35240),
            (32.7, 35998),
            (16.8, 25849),
        ] {
            assert!(pass1_held_main_loop(rtt, sync), "{rtt}");
        }
        // ... and the sync in chunks (TASK-0180 after).
        for (rtt, sync) in [
            (3.1, 17089),
            (3.3, 16140),
            (1.7, 15904),
            (3.9, 23893),
            (4.6, 29671),
        ] {
            assert!(!pass1_held_main_loop(rtt, sync), "{rtt}");
        }
    }
}
