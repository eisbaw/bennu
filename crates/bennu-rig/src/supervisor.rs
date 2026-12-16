//! Checkpoint supervisor, primary side (`bennu-rig supervise`): a process
//! of its own in the primary's network namespace, with its own QMP monitor
//! (`supervisor.sock`) and the output gate handed over by the rig. Two
//! capture modes:
//!
//! - full (PoC-A, PRD stage 1): QEMU saves the whole machine to the
//!   checkpoint file each epoch; the file is shipped as is
//!   (`checkpoint.rs`, receiver stores and renames it);
//! - delta (PoC-A2): guest RAM is a shared `memory-backend-file`; QEMU
//!   saves only device state (`x-ignore-shared`), and the supervisor finds
//!   the RAM pages that changed since the last batch by comparing the RAM
//!   file with its shadow of what the standby holds (`delta.rs`). The
//!   batch (changed pages + device state) is read from the shadow, which
//!   keeps the values at the cut, so the guest may run while it ships.
//! - cut (PoC-C, PRD stage 2): the fork's QMP `x-bennu-cut` does the
//!   cut inside QEMU with the guest stopped: device state into memory, then
//!   the final dirty sync (KVM dirty bitmap plus QEMU's own DMA writes),
//!   then the dirty pages, written to one file in the batch payload
//!   layout; the supervisor seals it (`delta::seal`) after cont, the
//!   device state as a delta against the parent's (`devdelta.rs`). Where
//!   nothing needs the guest held after the cut, one fused `x-bennu-cut`
//!   stops, cuts and resumes ([`cut_fork`]). No
//!   migration, no polling, no shadow. `cut-checked` adds the PoC-A2 page
//!   compare as a cross-check (it keeps a shadow): a changed page missing
//!   from the batch is printed as `missed-page <gpa>` and ends the run.
//!
//! Per epoch, strictly in this order:
//!
//! 1. QMP `stop`; gate `block` (the guest is stopped, so no frame produced
//!    after the cut joins the closing epoch);
//! 2. migrate to the checkpoint file (stock QEMU, `file:` URI on a tmpfs)
//!    and wait for `completed` and `postmigrate`; in delta mode the page
//!    compare runs meanwhile, in threads (QEMU's device save does not
//!    write guest RAM);
//! 3. `cont` (a completed migration leaves the VM in postmigrate, and a
//!    second migrate is refused until `cont`, so this order is fixed);
//! 4. ship over the replication link and wait for the standby's ack;
//! 5. gate `release` of E.
//!
//! One epoch in flight: the next cut waits for the release, and periodic
//! ticks that pass meanwhile are skipped (`checkpoint::next_tick`). When
//! to cut is the `--policy` (`policy.rs`, PRD decision 8): periodic,
//! sense, idle, output (the default) or output-bg (output plus background
//! cuts while nothing is held); every policy but periodic cuts
//! the seed at once.
//!
//! The gate (`--gate`, [`default_gate`] per capture mode):
//! - `queue` (cut modes): QEMU's `filter-bennu` on the guest's netdev
//!   (`gate_io.rs`). `x-bennu-cut` closes the epoch inside the cut (no
//!   block step before it); `x-bennu-release` releases it. Under
//!   `output` the trigger is QEMU's `X_BENNU_OUTPUT_HELD` event for the
//!   filling epoch; the stall watchdog asks the queue what it holds
//!   (`x-bennu-queue`) every [`WATCH`].
//! - `netlink` (full and delta modes): `sch_plug` on the uplink through
//!   one netlink socket; the output trigger polls its backlog.
//! - `tc`: `sch_plug` through `tc` processes, for comparison.
//!
//! Planted bugs:
//! - `--plant early-release` (TESTING.md "Guest server / PoC"): once the
//!   rig writes `early-release` to stdin (confirmed on stdout as
//!   `armed <t>`), every epoch whose cut comes later is released right
//!   after `cont` and never shipped, so its output leaves before any
//!   standby holds the state that produced it; `gate.log` shows each such
//!   release without an ack.
//! - `--plant drop-page` (delta, with `--epochs`): the last epoch's batch
//!   leaves out its highest changed page (`dropped-page <gpa>` on stdout),
//!   while the shadow believes it shipped: the full-state oracle must
//!   name that address.
//! - `--plant clear-dirty-bit` (cut-checked, with `--epochs`): at the
//!   last cut QEMU drops the dirty bit of the highest changed page before
//!   the copy (`planted-clear <gpa>`); the cross-check reports it as
//!   `missed-page <gpa>` without ending the run, so the oracle can run.
//! - `--plant fail-after-clear` (cut-checked, with `--victim GPA`,
//!   `--epochs`): the first cut whose compare shows the victim page changed
//!   fails inside QEMU right after the dirty bitmap was cleared
//!   (`planted-fail <E>`); the cut is retried once with the guest still
//!   stopped. Without QEMU re-marking the cleared bits the retried batch
//!   lacks every page of epoch E, which the cross-check reports
//!   (`missed-page`) without ending the run, so the oracle can run.
//! - `--plant blind-trigger` (`--policy output`): once armed by
//!   `blind-trigger` on stdin, the output trigger reads no held frames, so
//!   a held frame never causes a cut; the stall watchdog (real backlog)
//!   prints `stalled-epoch <E> frames <n> held-ms <t>` and ends the run.
//! - `--plant stall-mid-ship` (delta; a fault, not a bug): once armed by
//!   `stall-mid-ship` on stdin, the next batch is sent half way, then
//!   `stalled <epoch> <sent> <of>` on stdout and the supervisor hangs until
//!   killed: the rig kills the primary in the middle of a transfer.
//! - `--plant release-ahead` (`--gate queue`): once armed by
//!   `release-ahead` on stdin, the next release (of epoch E, after its
//!   ack) first says `release-ahead-wait <E>` and waits until the queue
//!   holds a frame of the filling epoch E+1 (the rig lets the client go
//!   on), then asks QEMU to release E+1's held frames too
//!   (`x-bennu-release` `plant-ahead`), a bug in the queue: `gate.log`
//!   says `release <E>`, and only the switch capture shows E+1's frames
//!   leaving before their ack. Once (`planted-release-ahead <E>`).
//! - `--plant dev-field` (cut, with `--keep-dev`): every batch's device
//!   state has [`DEV_FIELD`] changed before the seal (`planted-dev-field
//!   <field> epoch <E>`), so its CRC holds; the standby loads it at
//!   promotion, where the rig's device-state compare must name it.
//! - `--plant fail-fused` (cut, fused): once armed by `fail-fused` on
//!   stdin, the next fused `x-bennu-cut` fails right after the dirty bitmap
//!   was cleared (`planted-fail-fused <E>`); the fork resumes the VM it
//!   stopped, `query-status` says it runs, and the cut is retried fused.
//!   Once.
//! - `--plant dev-delta-base` (cut): from the first cut whose grandparent's
//!   device state differs from the parent's and encodes as a delta
//!   against it, the device state is encoded so, a base the standby does not
//!   hold (`planted-dev-delta-base <E>`); the standby must refuse the
//!   batch by the whole state's CRC.
//! - `--plant release-on-send` (cut, one batch in flight): every epoch is
//!   released as its batch goes to the socket, before the ack
//!   (`planted-release-on-send <E>`); caught when the kill lands while the
//!   batch is still in flight (TASK-0128: on a lossy WAN, not under loss
//!   alone on the rig's sub-millisecond link).
//! - `--plant late-hold` (`--gate queue`): the queue, installed passing,
//!   is switched on before the second cut instead of the first
//!   (`planted-late-hold <E>`), so epoch 2 leaves unheld; the gate oracle
//!   names it `early-frame` (TASK-0135).
//! - `--plant xor-base` (cut, `--pages xlz4`): the first batch after the
//!   seed with a page whose previous shipped version differs from the
//!   one before encodes that page against the older one
//!   (`planted-xor-base <gpa> epoch <E>`); the standby refuses batch E by
//!   its raw CRC (TASK-0098).
//!
//! `--pages raw|zlz4|xlz4` (cut; PoC-H, `bennu_pagecodec`): how a batch
//! carries its pages, encoded after cont. raw is today's batch, byte for
//! byte. zlz4: zero-page markers, else lz4. xlz4: each page XOR the
//! version the standby holds, then as zlz4; its base is the shadow, kept
//! as a full copy of guest RAM (128 MiB here), not a bounded cache. The
//! receiver decodes against its RAM file before the commit.
//!
//! `--preship R,K` (cut, raw pages, output or output-bg, K=1; PoC-F):
//! pre-ship rounds while the guest runs. Every R after the last cut the
//! supervisor asks QEMU for one round (`x-bennu-preship`: dirty sync and
//! clear while running, a countdown of K clean rounds per page), reads the
//! pages that came due from its mapping of the RAM file and sends them as
//! `preship <E>` (E the filling epoch; `delta.rs`). A page is so held back
//! for a retention tau of K*R to (K+1)*R after its last write; pages still
//! pending at the cut ride in its batch. Rounds are anchored on the last
//! cut, so tau at or above the interval between cuts ships nothing early:
//! today's batches. Each round is a `preship` line in `supervisor.log`;
//! the epoch's record sums them (`pre-rounds`, `pre-pages`, `pre-bytes`).
//! With the cross-check the shadow takes the pre-shipped pages as sent.
//!
//! `--live-seed N` (cut; TASK-0127, [`live_seed`]): before the first cut,
//! N passes over guest RAM while it runs (`x-bennu-seed-pass`), sent as
//! `seed <pass>` messages the standby writes straight into its RAM file;
//! the first cut then carries only what the last pass left dirty (zero
//! pages included). `--plant skip-seed-pass`: the last pass is cleared
//! and never sent.
//!
//! Every cut session starts with `x-bennu-restart` (TASK-0134, logged
//! `restart`): the QEMU may have cut for an earlier standby or
//! supervisor, and the new standby's RAM file is all zero, so every page
//! is dirty again and the non-shared blocks ship again. Not for a delta
//! rejoin (`--seed-base`), whose seed is the tracked set. The queue's
//! epochs go on: the gate adopts its filling epoch at attach, and the
//! session's first batch is that epoch with parent 0. `--plant
//! no-restart` (no `--live-seed`) leaves the restart out.
//!
//! Re-protection (TASK-0138, `--reprotect-ms`, default 1000 with a
//! witness): once unprotected, the supervisor tries the standby's address
//! that often ([`wait_for_standby`]); a receiver that answers the hello
//! of the current term (a node that came up as standby took it from the
//! witness's lease) gets a new session: restart, seed, the gate held
//! again before the first cut, the status file `protected yes`, stdout
//! `reprotected <T> epoch <E> unprotected-ms <ms>`. `--plant stale-hello`:
//! that hello carries the term before the sole grant. `--start sole`: a
//! promoted node's supervisor (its node agent starts it on the promoted
//! QEMU) begins there, unprotected under the term the witness granted
//! its standby (`sole-start term <T>`, stdout `unprotected <T>`), and its
//! first standby is a re-protection.
//!
//! `--keep-ram DIR` (cut): a plain copy of the whole RAM at each cut, taken
//! while the guest is stopped, as `DIR/<epoch>.ram`; the newest two stay.
//! The reference for a crash point's generation (the held cut or its
//! parent). Costs a 128 MiB copy per cut, so only crash-point runs use it.
//!
//! `--crash-point mid-cut|mid-transfer|after-ack` (cut; `crashpoint.rs`):
//! a test-only hook. Once armed by `crash-point` on stdin (`armed <t>`),
//! the next cut parks at the point, prints `held <point> epoch <E> parent
//! <P>` and hangs until killed: mid-cut once `x-bennu-cut` returned (guest
//! stopped, nothing sent), mid-transfer with half the batch sent,
//! after-ack with the ACK marked and the epoch not released.
//!
//! `--keep-dev DIR` (delta, cut): each epoch's device state as cut, before
//! any plant, in `DIR/<epoch>.dev`: the primary's side of the rig's
//! device-state compare at promotion.
//!
//! `--epochs N --reference FILE` (oracle runs): at the N-th cut, while the
//! guest is stopped, the whole RAM file is copied to FILE with a plain
//! copy (not through the page compare); the cut then goes on as any other
//! (cont, ship, ack). Once N is acknowledged the supervisor prints `done
//! N` and exits: FILE is the state the standby must now hold, taken on
//! the same path as every resumed cut a failover would promote.
//!
//! stdout lines for the rig: `ready <epoch>` once the first checkpoint is
//! stored and released, `armed <t>`, `dropped-page <gpa>`, `done <epoch>`;
//! with `--victim`, `victim-shipped <epoch>` for each batch carrying it.
//! Raw data: `supervisor.log` (one `checkpoint::EpochRecord` line per
//! epoch). Runs until killed (the rig kills it with the primary) or done;
//! any error ends it.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::gate::Mark;
use bennu_harness::text::now_ns;
use bennu_wire::crc32c::crc32c;

use crate::checkpoint::{self, EpochRecord};
use crate::crashpoint::{self, CrashPoint};
use crate::delta;
use crate::devdelta;
use crate::end::End;
use crate::evlog::Sink;
use crate::gate_io::{Driver, Gate};
use crate::mapping::Mapped;
use crate::phase::{self, Phase};
use crate::policy::{self, Obs, Policy, Trigger};
use crate::qmp::{self, Qmp};
use crate::rig::Result;
/// A result whose error says how the supervisor ends ([`End`]).
type Ended<T> = std::result::Result<T, End>;

/// Leave shared-file RAM blocks out of the migration stream (both sides).
pub const X_IGNORE_SHARED: &str = r#"{"execute": "migrate-set-capabilities", "arguments": {"capabilities": [{"capability": "x-ignore-shared", "state": true}]}}"#;
/// Effectively unlimited migration bandwidth (bytes/s; QEMU's own default
/// is 128 MiB/s). The VM is stopped during the save, so a throttle only
/// stretches the pause.
pub const MAX_BANDWIDTH: u64 = 1 << 40;
/// Threads comparing guest RAM with the shadow. Measured on the dev host
/// (128 MiB, loaded): 1 thread 28-50 ms, 4 about 21, 8 about 17, 16 no
/// better (memory bandwidth).
pub const COMPARE_THREADS: usize = 8;
/// Bounds connecting to QEMU and to the receiver at the start.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Bounds one migration to the file; a stopped 128 MiB guest takes well
/// under a second.
const MIGRATE_TIMEOUT: Duration = Duration::from_secs(30);
/// `query-migrate` polling interval: adds at most this to the pause.
const POLL: Duration = Duration::from_micros(500);
/// The queue's stall watchdog asks QEMU what it holds this often while
/// the supervisor waits for a cut (the trigger itself is an event).
pub const WATCH: Duration = Duration::from_millis(50);
/// Bounds the planted release-ahead's wait for the client's reply.
const PLANT_WAIT: Duration = Duration::from_secs(10);

/// Which output gate the supervisor drives (`--gate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateKind {
    /// `sch_plug` through one netlink socket.
    Netlink,
    /// `sch_plug` through `tc` processes.
    Tc,
    /// QEMU's `filter-bennu`.
    Queue,
}

impl GateKind {
    pub fn word(self) -> &'static str {
        match self {
            GateKind::Netlink => "netlink",
            GateKind::Tc => "tc",
            GateKind::Queue => "queue",
        }
    }

    pub fn parse(s: &str) -> Result<GateKind> {
        match s {
            "netlink" => Ok(GateKind::Netlink),
            "tc" => Ok(GateKind::Tc),
            "queue" => Ok(GateKind::Queue),
            g => Err(format!("--gate {g}: known: queue, netlink, tc")),
        }
    }
}

/// The gate a capture mode (`--capture`, `None`: full checkpoints) runs
/// behind unless `--gate` says otherwise: the in-QEMU queue where the cut
/// is the fork's (`x-bennu-cut` closes its epochs), `sch_plug` through
/// netlink for the stock-QEMU modes.
pub fn default_gate(capture: Option<&str>) -> GateKind {
    match capture {
        Some("cut" | "cut-checked") => GateKind::Queue,
        _ => GateKind::Netlink,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    None,
    EarlyRelease,
    DropPage,
    /// Not a bug, a fault: once armed, the next batch is sent half way and
    /// the supervisor hangs (`stalled <epoch>` on stdout) until killed, so
    /// the rig can kill the primary in the middle of a transfer.
    StallMidShip,
    /// PoC-C, with the cross-check and `--epochs`/`--reference`: at the
    /// last cut QEMU drops the dirty bit of the highest changed page before
    /// the copy (`plant-clear-page`), a write the tracking missed. The
    /// cross-check and the full-state oracle must both name its address.
    ClearDirtyBit,
    /// PoC-D, `--policy output`: once armed by `blind-trigger` on stdin,
    /// the cut trigger no longer sees what the gate holds (it reads 0
    /// held frames). A held frame then never causes a cut: the stall
    /// watchdog, which reads the real backlog, must report the stalled
    /// epoch (`stalled-epoch <E> frames <n> held-ms <t>`) and end the run.
    BlindTrigger,
    /// PoC-C fault, with the cross-check, `--victim`, `--epochs` and
    /// `--reference`: the first cut whose compare shows the victim page
    /// changed fails in QEMU right after the dirty bitmap was cleared
    /// (`planted-fail <E>`); the supervisor retries it once. QEMU must have
    /// re-marked the cleared bits, so the retried batch carries the victim.
    /// A missed page does not end the run, so the oracle can name it.
    FailAfterClear,
    /// PoC-C: in every batch the device state's [`DEV_FIELD`] is changed
    /// before the batch is sealed, so its CRC is valid and the transport
    /// check (stream equals the kept copy) cannot see it; `--keep-dev`
    /// keeps the state as cut. The standby loads the changed field at
    /// promotion, and the device-state compare must name exactly it.
    DevField,
    /// PoC-C (TASK-0056): the last byte of the non-shared blocks a cut
    /// after the seed ships again (a guest reset rewrote them) is flipped
    /// before the seal; the promoted standby's blocks must differ from the
    /// primary's in exactly that byte, which shows promotion loads the
    /// re-shipped copy, not the seed's.
    ReshipRomByte,
    /// PoC-E, `--gate queue`: once armed by `release-ahead` on stdin, the
    /// next release also lets out the filling epoch, inside QEMU; the log
    /// stays truthful about what the supervisor asked for.
    ReleaseAhead,
    /// PoC-C: from the first cut whose grandparent's device state differs
    /// from the parent's on, the device state is encoded as a delta
    /// against the grandparent's instead of the parent's
    /// (`planted-dev-delta-base <E>`): a base the standby does not hold.
    /// Its check of the whole state's CRC must refuse the batch.
    DevDeltaBase,
    /// PoC-C fault on the shipping path: once armed by `fail-fused` on
    /// stdin, the next cut is fused and fails inside QEMU right after the
    /// dirty bitmap was cleared (`planted-fail-fused <E>`), which leaves the
    /// VM stopped; the supervisor retries unfused in the same stopped
    /// window, then conts. Once. QEMU must have re-marked the cleared bits,
    /// or the retried batch lacks the pages epoch E wrote.
    FailFused,
    /// PoC-H, `--pages xlz4`: the first batch after the seed that carries a
    /// page the batch before it also carried, and whose two versions
    /// differ, encodes its highest such page against the older one (the
    /// grandparent's), a base the standby does not hold
    /// (`planted-xor-base <gpa> epoch <E>`). The batch CRC covers the
    /// encoded bytes; the standby must refuse E by the raw batch's CRC.
    XorBase,
    /// PoC-G, `--inflight` above 1: on the ack of E, the supervisor also
    /// releases E+1 when it is in flight (`planted-release-next <E+1>`),
    /// before the standby committed it. From the start, not armed.
    ReleaseNext,
    /// PoC-C: every cut asks QEMU to leave the per-queue virtio state of
    /// queue [`DROP_VQ`] on out of the device state (`plant-drop-vq`), as a
    /// save that stopped too early would. The standby promotes with
    /// virtio-net's TX queue unset, so the journey must fail.
    DropVq,
    /// PoC-C, one batch in flight: every epoch is released as its batch is
    /// handed to the socket, before the standby's ack (`--plant
    /// release-on-send`). A reply can then leave while its batch is still
    /// in flight; a link that loses or delays the batch widens the window
    /// a kill must land in for the standby to lack the reply's state.
    /// From the start, not armed.
    ReleaseOnSend,
    /// Live seed (`--live-seed N`): the last pass clears its dirty bits in
    /// QEMU but is never sent (`planted-skip-seed-pass <N> pages <n>`; its
    /// page indices in `<file>.skipped`), so the standby lacks every page
    /// that pass carried and no later write repaired. The full-state
    /// oracle must find only such pages.
    SkipSeedPass,
    /// The queue: switched on before the second cut instead of the first
    /// (`planted-late-hold`), so the output of the epoch after the first
    /// protected cut leaves before its ack. From the start, not armed.
    LateHold,
    /// TASK-0134, cut capture without `--live-seed`: the session starts
    /// without `x-bennu-restart` (`planted-no-restart`). On a QEMU that
    /// cut before, the seed cut then carries only the pages dirty since
    /// that cut, and the new standby lacks the rest of RAM: the full-state
    /// oracle must name pages the standby holds as zero.
    NoRestart,
    /// TASK-0143, re-protection: the hello to a new standby carries the
    /// term before the sole grant (`planted-stale-hello <T>`), as an old
    /// primary that lost the lease would. The receiver, which took the
    /// witness's term, must refuse it, naming both terms.
    StaleHello,
    /// TASK-0157: a replication stream error (closed, reset, a failed
    /// write) ends the supervisor holding, as before a lost standby took
    /// the sole path. From the start, not armed.
    ExitOnStreamError,
    /// TASK-0158: an ack releases its epoch however long it waited, without
    /// reading the lease first. From the start, not armed.
    ReleaseOnAnyAck,
    /// TASK-0136: where the primary would ask the witness for the next term
    /// (its batch unacked past `--unprotected-after`, or the standby lost),
    /// it serves on unprotected under that term without asking
    /// (`planted-open-without-grant <T>`). From the start, not armed.
    OpenWithoutGrant,
    /// TASK-0133: once armed by `false-qemu-gone` on stdin, both
    /// heartbeats say QEMU is gone ([`crate::detect::QEMU_GONE`]) while it
    /// runs. The standby claims at once; the witness must fence the live
    /// primary before its grant: one emitter.
    FalseQemuGone,
    /// TASK-0132: once armed by `false-uplink-down` on stdin, the uplink
    /// watcher reads the carrier as down, so the supervisor steps down
    /// (its heartbeats say so) while its uplink works.
    FalseUplinkDown,
    /// The queue's old mode switch (`x-plant-same-epoch`, set before the
    /// gate opens): opening does not close the filling epoch, and holding
    /// again lowers the released watermark instead. A re-protected
    /// session's first cut then closes the epoch the open let out, which
    /// the gate oracle must refuse. From the start, not armed.
    SameEpochSwitch,
}

/// The field `--plant dev-field` changes: the 16550 scratch register of
/// the console UART (`vmstate_serial`), which only the guest's boot probe
/// reads, so the promoted guest serves on.
pub const DEV_FIELD: &str = "serial/state/scr";
/// Its section, and its offset in the section's fields: `divider` (u16)
/// and seven u8 registers come first.
const DEV_FIELD_SECTION: &str = "serial";
const DEV_FIELD_OFFSET: usize = 9;
const DEV_FIELD_XOR: u8 = 0x5a;

/// The first virtio queue `--plant drop-vq` leaves out: virtio-net's TX
/// queue (0 is RX, 2 the control queue).
const DROP_VQ: u16 = 1;

impl Plant {
    /// The stdin line that arms it, for plants armed by the rig.
    fn stdin_word(self) -> Option<&'static str> {
        match self {
            Plant::EarlyRelease => Some("early-release"),
            Plant::StallMidShip => Some("stall-mid-ship"),
            Plant::BlindTrigger => Some("blind-trigger"),
            Plant::ReleaseAhead => Some("release-ahead"),
            Plant::FailFused => Some("fail-fused"),
            Plant::FalseQemuGone => Some("false-qemu-gone"),
            Plant::FalseUplinkDown => Some("false-uplink-down"),
            Plant::None
            | Plant::DropPage
            | Plant::ClearDirtyBit
            | Plant::FailAfterClear
            | Plant::DevField
            | Plant::ReshipRomByte
            | Plant::DevDeltaBase
            | Plant::XorBase
            | Plant::ReleaseNext
            | Plant::ReleaseOnSend
            | Plant::DropVq
            | Plant::SkipSeedPass
            | Plant::LateHold
            | Plant::NoRestart
            | Plant::StaleHello
            | Plant::ExitOnStreamError
            | Plant::ReleaseOnAnyAck
            | Plant::OpenWithoutGrant
            | Plant::SameEpochSwitch => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capture {
    /// PoC-A: the whole machine per epoch.
    Full,
    /// PoC-A2: device state plus the changed pages of this RAM file.
    Delta { ram: PathBuf },
    /// PoC-C: the fork's `x-bennu-cut` (device state, final dirty sync,
    /// dirty pages) on this shared RAM file; with `cross_check`, every cut
    /// also runs the PoC-A2 page compare and fails on a changed page the
    /// batch lacks.
    Cut { ram: PathBuf, cross_check: bool },
}

/// Who this primary is at the witness, and under which term it serves.
#[derive(Debug, Clone)]
pub struct Serving {
    pub witness: SocketAddr,
    pub term: u64,
    pub node: String,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// The primary VM's directory (its `supervisor.sock`).
    pub vm_dir: PathBuf,
    /// `gate.log` of the gate the rig installed and handed over.
    pub gate_log: PathBuf,
    /// The receiver on the standby's replication address.
    pub standby: SocketAddr,
    /// When to cut (PRD decision 8).
    pub policy: Policy,
    /// The output gate the rig installed.
    pub gate: GateKind,
    /// The migration stream file on the primary's tmpfs (whole machine or
    /// device state only); overwritten per epoch.
    pub file: PathBuf,
    /// `supervisor.log`.
    pub log: PathBuf,
    pub plant: Plant,
    pub capture: Capture,
    /// Stop after this many epochs; with `reference`, the copy of RAM at
    /// the last cut.
    pub epochs: Option<u64>,
    pub reference: Option<PathBuf>,
    /// PoC-C, cross-check: the guest address of a page the rig watches.
    /// Each batch carrying it prints `victim-shipped <E>`; it is also the
    /// page `--plant fail-after-clear` waits for.
    pub victim: Option<u64>,
    /// Delta and cut modes: each epoch's device state, as cut and before
    /// any plant, goes to `<dir>/<epoch>.dev` (the primary's side of the
    /// device-state compare at promotion).
    pub keep_dev: Option<PathBuf>,
    /// Cut mode: a plain copy of the whole RAM at each cut, taken while the
    /// guest is stopped, as `<dir>/<epoch>.ram`; only the newest two are
    /// kept (a crash point activates the held cut or its parent).
    pub keep_ram: Option<PathBuf>,
    /// Test-only hook: once armed by [`crashpoint::ARM`] on stdin, the next
    /// cut parks at this point (`held ...` on stdout) until killed.
    pub crash_point: Option<CrashPoint>,
    /// Failure detection: the standby detector's UDP address and the
    /// heartbeat period ([`start_heartbeat`]).
    pub heartbeat: Option<(SocketAddr, Duration)>,
    /// The witness's address: the same heartbeats go there too, from a
    /// second sender (PRD decision 15). Only with `heartbeat`.
    pub witness_heartbeat: Option<SocketAddr>,
    /// The witness lease this primary serves under: said in the hello
    /// that opens the replication stream (TASK-0143).
    pub serving: Option<Serving>,
    /// PRD decision 15: once a batch has waited this long for its ack,
    /// ask the witness for the next term and, on the grant, serve on
    /// unprotected (`None`: never, hold as long as it takes). Cut capture
    /// with one batch in flight only; needs `serving`.
    pub unprotected_after: Option<Duration>,
    /// TASK-0138: once unprotected, try the standby's address this often
    /// and seed whatever standby answers the hello of the current term
    /// (`None`: unprotected for good). Needs `unprotected_after`.
    pub reprotect: Option<Duration>,
    /// Cut mode: fuse stop, cut and cont into one `x-bennu-cut` where
    /// nothing needs the guest held after the cut (`--fuse no`: never, for
    /// comparison).
    pub fuse: bool,
    /// Cut mode (PoC-J, `--frames yes`): each batch carries the guest frames
    /// the gate holds for its epoch, which a promoted standby re-emits.
    pub frames: bool,
    /// `--waterlevel yes`: sample the queue (`waterlevel.rs`, `queue.log`)
    /// on a monitor of its own; for eval runs (weather), off the shipping
    /// path otherwise.
    pub waterlevel: bool,
    /// Cut mode (PoC-H, `--pages`): how a batch carries its page data.
    pub pages: delta::Encoding,
    /// PoC-G, `--inflight`: batches shipped and not yet acknowledged at
    /// once (1: each cut waits for the release of the one before).
    pub inflight: u64,
    /// PoC-F, `--preship R,K`: a pre-ship round every R after the last
    /// cut; a page ships once clean for K rounds (1 to 3).
    pub preship: Option<(Duration, u8)>,
    /// Cut mode, `--live-seed N` (TASK-0127): N passes over RAM while the
    /// guest runs before the first cut ([`live_seed`]); 0: the first cut
    /// reads all of RAM with the guest stopped.
    pub live_seed: u8,
    /// `--seed-base FILE` (TASK-0116, rejoin): page indices (u64 LE) the
    /// first live seed pass ships besides QEMU's dirty set: where the
    /// standby's RAM file (the old primary's) may differ from this
    /// guest's. Its file is not all zero, so no page is skipped as zero.
    pub seed_base: Option<PathBuf>,
    /// `--status FILE`: the status file (`None`: `status` beside `log`).
    pub status: Option<PathBuf>,
    /// `--start sole` (TASK-0138): no standby at the start. A promoted
    /// node's primary serves on under its term (status `protected no`,
    /// stdout `unprotected <T>`) and seeds the first standby that answers
    /// the hello of its term, as after a sole grant. Needs `serving`,
    /// `reprotect` and the queue gate.
    pub start_sole: bool,
    /// `--uplink IF` (TASK-0132): the client uplink whose carrier this
    /// supervisor watches; down for [`crate::uplink::UPLINK_DOWN`], both
    /// heartbeats say it steps down. Needs `heartbeat`.
    pub uplink: Option<String>,
}

impl Config {
    /// The plant this run arms; [`Plant::None`] in a build without plants,
    /// a constant there, so every plant branch folds away.
    pub fn plant(&self) -> Plant {
        if crate::PLANTS {
            self.plant
        } else {
            Plant::None
        }
    }
}

/// PoC-F: the pre-ship rounds of the filling epoch (see `--preship`).
struct Preship {
    period: Duration,
    rounds: u8,
    /// QEMU's index file of the pages due, beside the cut file.
    file: PathBuf,
    /// The next round, anchored on the last cut.
    next: Instant,
    /// Rounds, pages and bytes of the filling epoch so far.
    done: (u64, u64, u64),
}

impl Preship {
    /// One round: ask QEMU, ship the pages that came due as pre-ship
    /// message of `epoch` (read from the RAM mapping after QEMU cleared
    /// their bits, so a write racing the read marks them dirty again and
    /// the cut carries them), log it, and schedule the next round.
    fn round(
        &mut self,
        qmp: &mut Qmp,
        link: &mut TcpStream,
        f: &mut Fork,
        epoch: u64,
        log: &mut Sink,
    ) -> Result<()> {
        let t0 = now_ns();
        let reply = qmp.execute(&format!(
            r#"{{"execute": "x-bennu-preship", "arguments": {{"filename": "{}", "rounds": {}}}}}"#,
            opt_path(&self.file)?,
            self.rounds
        ))?;
        let n = qmp::field_u64(&reply, "pages")?;
        let mut bytes = 0;
        if n > 0 {
            let raw =
                std::fs::read(&self.file).map_err(|e| format!("{}: {e}", self.file.display()))?;
            if raw.len() as u64 != n * 8 {
                return Err(format!(
                    "x-bennu-preship: {n} pages, the index file has {} bytes",
                    raw.len()
                ));
            }
            let idx: Vec<u64> = raw
                .as_chunks::<8>()
                .0
                .iter()
                .map(|b| u64::from_le_bytes(*b))
                .collect();
            let (h, payload) = delta::encode_preship(epoch, &idx, f.live.as_slice());
            if let Some(sh) = f.shadow.as_mut() {
                // The shadow models the standby, which stages what was sent.
                shadow_take(sh, &idx, &payload);
            }
            let line = h.line();
            link.write_all(line.as_bytes())
                .and_then(|()| link.write_all(&payload))
                .map_err(|e| format!("preship {epoch}: send: {e}"))?;
            bytes = (line.len() + payload.len()) as u64;
        }
        let t1 = now_ns();
        self.done.0 += 1;
        self.done.1 += n;
        self.done.2 += bytes;
        writeln!(
            log,
            "preship {epoch} t {t0} pages {n} dirty {} pending {} bytes {bytes} sync-us {} \
             scan-us {} round-us {}",
            qmp::field_u64(&reply, "dirty")?,
            qmp::field_u64(&reply, "pending")?,
            qmp::field_u64(&reply, "sync-us")?,
            qmp::field_u64(&reply, "scan-us")?,
            (t1 - t0) / 1000
        )
        .map_err(|e| format!("supervisor log: {e}"))?;
        self.next += self.period;
        let now = Instant::now();
        if self.next <= now {
            // A round slower than the period: no catching up.
            self.next = now + self.period;
        }
        Ok(())
    }
}

/// The union of two ascending page lists, ascending, each page once. Pure.
fn union_sorted(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut v: Vec<u64> = a.iter().chain(b).copied().collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The shadow takes the pages of a loose-pages `payload` of `idx`.
fn shadow_take(sh: &mut [u8], idx: &[u64], payload: &[u8]) {
    let data = &payload[idx.len() * 8..];
    for (&p, d) in idx.iter().zip(data.as_chunks::<{ delta::PAGE }>().0) {
        let o = p as usize * delta::PAGE;
        sh[o..o + delta::PAGE].copy_from_slice(d);
    }
}

/// Pages per live seed message: bounds the supervisor's and the
/// standby's buffer (64 MiB of page data), not the pass.
const SEED_CHUNK: usize = 16384;

/// Pages a live seed pass may leave for the first cut, which ships them
/// with the guest stopped: about a steady cut's worth (TASK-0155).
pub const SEED_SMALL: usize = 256;

/// Why the live seed ends after pass `pass` of at most `cap`, which found
/// `pages` dirty (the pass before: `prev`); `None`: run another. It ends
/// once a pass is small enough for the first cut, stops shrinking (the
/// guest dirties as fast as the link ships: more passes cannot help), or
/// reaches the cap. Pure.
pub fn seed_end(pass: u8, cap: u8, pages: usize, prev: Option<usize>) -> Option<&'static str> {
    if pages <= SEED_SMALL {
        Some("small")
    } else if prev.is_some_and(|p| pages >= p) {
        Some("not-shrinking")
    } else if pass >= cap {
        Some("cap")
    } else {
        None
    }
}

/// Live seed (TASK-0127, `--live-seed N`): passes over guest RAM while
/// it runs, before the first cut, until [`seed_end`] (N is the cap;
/// TASK-0155), logged `seed-end <pass> reason <why> pages <n>`. Each pass asks QEMU to clear the dirty
/// bits it holds (`x-bennu-seed-pass`; the first pass: every page) and
/// sends those pages, read from the RAM mapping after the clear, as
/// `seed <pass>` messages the standby writes straight into its RAM file.
/// The first pass leaves out zero pages (the standby's file starts all
/// zero), judged here and not in QEMU, which would hold its BQL through
/// all of RAM and stall the guest. A write that races the read marks the
/// page dirty again, so a later pass or the first cut carries it; the
/// first cut then ships what the last pass left dirty, with the guest
/// stopped, and makes the standby's copy exact. One `seed-pass` line per
/// pass in `supervisor.log`.
///
/// `lost_after` (`--unprotected-after`): a write that makes no progress
/// for that long, or fails, means the standby is gone (TASK-0157): the
/// seed stops and returns why, for the caller to take the sole path.
/// Without it a failed write is an error.
#[allow(clippy::too_many_arguments)]
fn live_seed(
    qmp: &mut Qmp,
    link: &mut TcpStream,
    lost_after: Option<Duration>,
    ram: &File,
    base: Option<Vec<u64>>,
    f: &mut Fork,
    file: &Path,
    passes: u8,
    skip_last: bool,
    log: &mut Sink,
) -> Result<Option<String>> {
    // A zero timeout is refused by the socket: at least 1 ms.
    link.set_write_timeout(lost_after.map(|d| d.max(Duration::from_millis(1))))
        .map_err(|e| format!("replication socket timeout: {e}"))?;
    let idx_file = file.with_extension("seed");
    let mut prev = None;
    for pass in 1..=passes {
        let t0 = now_ns();
        let reply = qmp.execute(&format!(
            r#"{{"execute": "x-bennu-seed-pass", "arguments": {{"filename": "{}"}}}}"#,
            opt_path(&idx_file)?
        ))?;
        let qmp_t = now_ns();
        let n = qmp::field_u64(&reply, "pages")?;
        let raw = std::fs::read(&idx_file).map_err(|e| format!("{}: {e}", idx_file.display()))?;
        if raw.len() as u64 != n * 8 {
            return Err(format!(
                "x-bennu-seed-pass: {n} pages, the index file has {} bytes",
                raw.len()
            ));
        }
        let mut idx: Vec<u64> = raw
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| u64::from_le_bytes(*b))
            .collect();
        if let (1, Some(b)) = (pass, &base) {
            // A rejoin: the standby's file is the old primary's RAM.
            idx = union_sorted(&idx, b);
        } else if pass == 1 {
            // The standby's file starts all zero: leave out the holes of
            // the RAM file (never written; reading them would allocate
            // them) and pages that read zero. A write after QEMU's clear
            // marks its page dirty again, so a later pass carries it.
            let ranges = crate::mapping::data_ranges(ram)
                .map_err(|e| format!("seed pass 1: data ranges: {e}"))?;
            let live = f.live.as_slice();
            idx.retain(|&p| {
                crate::mapping::in_ranges(&ranges, p * delta::PAGE as u64)
                    // An OR vectorises; a zero page is read whole anyway.
                    && page_of(live, p).iter().fold(0, |a, &b| a | b) != 0
            });
        }
        let mut bytes = 0;
        let end = seed_end(pass, passes, idx.len(), prev);
        let planted = skip_last && end.is_some();
        if planted {
            if idx.is_empty() {
                return Err(format!("plant void: seed pass {pass} found no dirty page"));
            }
            let kept = file.with_extension("skipped");
            let le: Vec<u8> = idx.iter().flat_map(|p| p.to_le_bytes()).collect();
            std::fs::write(&kept, le).map_err(|e| format!("{}: {e}", kept.display()))?;
            say(&format!(
                "planted-skip-seed-pass {pass} pages {}",
                idx.len()
            ))?;
        } else {
            for chunk in idx.chunks(SEED_CHUNK) {
                let (h, payload) = delta::encode_loose(
                    delta::Loose::Seed,
                    u64::from(pass),
                    chunk,
                    f.live.as_slice(),
                );
                if let Some(sh) = f.shadow.as_mut() {
                    shadow_take(sh, chunk, &payload);
                }
                let line = h.line();
                let sent = link
                    .write_all(line.as_bytes())
                    .and_then(|()| link.write_all(&payload));
                match sent {
                    Ok(()) => {}
                    Err(e) if lost_after.is_some() => {
                        return Ok(Some(format!("seed pass {pass}: send: {e}")));
                    }
                    Err(e) => return Err(format!("seed pass {pass}: send: {e}")),
                }
                bytes += (line.len() + payload.len()) as u64;
            }
        }
        let t1 = now_ns();
        writeln!(
            log,
            "seed-pass {pass} t {t0} pages {} dirty {n} bytes {bytes} sync-us {} scan-us {} \
             qmp-us {} pass-us {}{}",
            idx.len(),
            qmp::field_u64(&reply, "sync-us")?,
            qmp::field_u64(&reply, "scan-us")?,
            (qmp_t - t0) / 1000,
            (t1 - t0) / 1000,
            if planted { " planted-skipped" } else { "" }
        )
        .map_err(|e| format!("supervisor log: {e}"))?;
        if let Some(why) = end {
            writeln!(log, "seed-end {pass} reason {why} pages {}", idx.len())
                .map_err(|e| format!("supervisor log: {e}"))?;
            break;
        }
        prev = Some(idx.len());
    }
    f.live_seeded = true;
    link.set_write_timeout(None)
        .map_err(|e| format!("replication socket timeout: {e}"))?;
    Ok(None)
}

/// Start a new session in QEMU for a standby whose RAM file is all zero
/// (`x-bennu-restart`, TASK-0134): every page dirty, nothing counted as
/// shipped, so the seed carries all of RAM even if this QEMU cut for an
/// earlier standby. Logged `restart t <t> us <us>`.
fn restart(qmp: &mut Qmp, log: &mut Sink) -> Result<()> {
    let t0 = now_ns();
    qmp.execute(r#"{"execute": "x-bennu-restart"}"#)?;
    writeln!(log, "restart t {t0} us {}", (now_ns() - t0) / 1000)
        .map_err(|e| format!("supervisor log: {e}"))
}

/// Delta mode: the guest's RAM file and the shadow of the generation the
/// standby holds once the batch in flight is applied. The shadow moves to
/// the new cut at the cut, before the ack: right only because every path
/// without an ack ends the supervisor (a retry or a skipped epoch would
/// have to keep the old shadow).
struct Delta {
    live: Mapped,
    shadow: Vec<u8>,
    /// The generation the next batch applies to (0: all-zero RAM, which a
    /// fresh standby RAM file is).
    parent: u64,
}

/// Cut mode (PoC-C): QEMU finds and copies the dirty pages; the RAM file
/// is mapped only for the reference copy and the cross-check. The shadow
/// (`Some` with the cross-check or `xlz4` pages) models the standby: it
/// moves only by applying a sealed batch, so a page a batch lacks stays
/// visible, and it is the base `xlz4` encodes against (a full copy of
/// guest RAM, not a bounded hot-page cache).
struct Fork {
    live: Mapped,
    shadow: Option<Vec<u8>>,
    /// `cut-checked`: the page compare runs at every cut.
    cross_check: bool,
    /// `--pages` (PoC-H).
    pages: delta::Encoding,
    /// `--plant xor-base`, until it fired: the shadow's values of the pages
    /// the last batch overwrote (their grandparent version).
    older_pages: Option<HashMap<u64, Vec<u8>>>,
    parent: u64,
    /// `--victim`, as a page index.
    victim: Option<u64>,
    /// The planted fault, until it fired: the victim page it waits for.
    fail_victim: Option<u64>,
    /// The device state the standby holds (the parent's, as shipped): the
    /// base of the next delta; `None` before the seed is acknowledged.
    held_dev: Option<Vec<u8>>,
    /// The one before it (grandparent's), for `--plant dev-delta-base`.
    older_dev: Option<Vec<u8>>,
    /// `--fuse`.
    fuse: bool,
    /// `--frames`.
    frames: bool,
    /// Live seed passes wrote the standby's RAM file: the first cut must
    /// not skip zero pages.
    live_seeded: bool,
    /// The buffer the next cut is read into (the last raw batch's).
    buf: Vec<u8>,
}

impl Fork {
    /// TASK-0138: a new standby, whose RAM file is all zero and which holds
    /// no device state: the next batch is a seed again (parent 0).
    fn new_session(&mut self) {
        self.parent = 0;
        self.held_dev = None;
        self.older_dev = None;
        self.live_seeded = false;
        if let Some(sh) = self.shadow.as_mut() {
            sh.fill(0);
        }
        if let Some(p) = self.older_pages.as_mut() {
            p.clear();
        }
    }
}

/// What a PoC-C cut plants.
#[derive(Debug, Clone, Copy)]
struct ForkPlants {
    clear_page: bool,
    dev_field: bool,
    dev_delta_base: bool,
    /// `--plant fail-fused`, armed and not yet fired.
    fail_fused: bool,
    drop_vq: bool,
    reship_rom_byte: bool,
}

/// What a PoC-C cut keeps for the rig, besides the batch.
#[derive(Debug, Clone, Copy)]
struct Keep<'a> {
    /// Oracle runs: the whole RAM, and the device state as `<file>.dev`.
    reference: Option<&'a Path>,
    /// `--keep-dev`.
    dev: Option<&'a Path>,
    /// `--keep-ram`.
    ram: Option<&'a Path>,
}

/// `--keep-ram`: RAM at the cut of `epoch` as `<dir>/<epoch>.ram`; the copy
/// of `epoch - 2` goes first (the tmpfs holds two copies beside the guest
/// RAM, not three), so the held cut and its parent stay.
fn keep_ram_copy(dir: &Path, epoch: u64, live: &[u8]) -> Result<()> {
    if let Some(old) = epoch.checked_sub(2) {
        let o = dir.join(format!("{old}.ram"));
        match std::fs::remove_file(&o) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                return Err(format!("keep RAM: {}: {e}", o.display()));
            }
            _ => {}
        }
    }
    let p = dir.join(format!("{epoch}.ram"));
    std::fs::write(&p, live).map_err(|e| format!("keep RAM: {}: {e}", p.display()))?;
    Ok(())
}

/// Crash-point hook: say `held ...` and park until killed.
fn hold_at(p: CrashPoint, epoch: u64, parent: u64) -> Result<()> {
    say(&crashpoint::held_line(p, epoch, parent))?;
    crashpoint::park()
}

/// `--keep-dev`: the device state of `epoch` as cut.
fn keep_dev_state(dir: Option<&Path>, epoch: u64, blob: &[u8]) -> Result<()> {
    let Some(dir) = dir else { return Ok(()) };
    let p = dir.join(format!("{epoch}.dev"));
    std::fs::write(&p, blob).map_err(|e| format!("keep device state: {}: {e}", p.display()))
}

/// Offset of [`DEV_FIELD`] in a device-state stream. Pure.
fn dev_field_offset(blob: &[u8]) -> Result<usize> {
    let at = crate::oracle::section_fields_at(blob, DEV_FIELD_SECTION)
        .map_err(|e| format!("plant void: {e}"))?
        + DEV_FIELD_OFFSET;
    if at >= blob.len() {
        return Err(format!("plant void: {DEV_FIELD} past the stream's end"));
    }
    Ok(at)
}

/// A sealed PoC-C batch and the changed pages it lacks (cross-check).
struct ForkBatch {
    header: delta::Header,
    payload: Vec<u8>,
    /// The whole device state as shipped (a plant included): the base of
    /// the next delta once acknowledged.
    dev: Vec<u8>,
    missed: Vec<u64>,
    carries_victim: bool,
}

/// Protect, and serve, until the supervisor ends ([`End`]): the primary's
/// QEMU closing a monitor is [`End::PrimaryGone`] (every monitor the
/// supervisor holds is that QEMU's).
pub fn run(cfg: &Config) -> Ended<()> {
    match serve(cfg) {
        Err(End::Fatal(e)) if crate::qmp::closed_seen() => {
            last_gasp(cfg);
            Err(End::PrimaryGone(e))
        }
        r => r,
    }
}

/// QEMU is gone: say so to the standby and the witness from this thread
/// before the process exits, so they claim and grant at once instead of
/// waiting out a silence (TASK-0133). The heartbeat threads say the same
/// from the close on, but sleep between sends and end with the process.
/// Best effort: a lost datagram costs the silent bound, as before.
fn last_gasp(cfg: &Config) {
    let Some((to, _)) = cfg.heartbeat else { return };
    let beat = crate::detect::render(0, now_ns(), crate::detect::QEMU_GONE, PHASE.get());
    let sock = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(e) => return eprintln!("bennu-rig supervise: last gasp: socket: {e}"),
    };
    for a in std::iter::once(to).chain(cfg.witness_heartbeat) {
        if let Err(e) = sock.send_to(beat.as_bytes(), a) {
            eprintln!("bennu-rig supervise: last gasp to {a}: {e}");
        }
    }
}

fn serve(cfg: &Config) -> Ended<()> {
    check_config(cfg)?;
    if let Some(s) = &cfg.serving {
        holds_lease(s)?;
    }
    for d in [&cfg.keep_dev, &cfg.keep_ram].into_iter().flatten() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let mut qmp = connect_qmp(&cfg.vm_dir)?;
    let params = format!(
        r#"{{"execute": "migrate-set-parameters", "arguments": {{"max-bandwidth": {MAX_BANDWIDTH}}}}}"#
    );
    qmp.execute(&params)?;
    let mut delta = match &cfg.capture {
        Capture::Full => None,
        Capture::Delta { ram } => {
            // RAM blocks backed by shared files stay out of the stream.
            qmp.execute(X_IGNORE_SHARED)?;
            let f = File::open(ram).map_err(|e| format!("{}: {e}", ram.display()))?;
            let live = Mapped::read_only(&f).map_err(|e| format!("map {}: {e}", ram.display()))?;
            let shadow = vec![0u8; live.as_slice().len()];
            Some(Delta {
                live,
                shadow,
                parent: 0,
            })
        }
        Capture::Cut { .. } => None,
    };
    let mut fork = match &cfg.capture {
        Capture::Cut { ram, cross_check } => {
            // The stream carries the capability in its configuration
            // section; the standby, which sets it, refuses a mismatch.
            qmp.execute(X_IGNORE_SHARED)?;
            let f = File::open(ram).map_err(|e| format!("{}: {e}", ram.display()))?;
            let live = Mapped::read_only(&f).map_err(|e| format!("map {}: {e}", ram.display()))?;
            let needs_shadow = *cross_check || cfg.pages == delta::Encoding::Xlz4;
            let shadow = needs_shadow.then(|| vec![0u8; live.as_slice().len()]);
            Some(Fork {
                live,
                shadow,
                cross_check: *cross_check,
                pages: cfg.pages,
                older_pages: (cfg.plant() == Plant::XorBase).then(HashMap::new),
                parent: 0,
                victim: cfg.victim.map(|g| g / delta::PAGE as u64),
                fail_victim: cfg
                    .victim
                    .filter(|_| cfg.plant() == Plant::FailAfterClear)
                    .map(|g| g / delta::PAGE as u64),
                held_dev: None,
                older_dev: None,
                fuse: cfg.fuse,
                frames: cfg.frames,
                live_seeded: false,
                buf: Vec::new(),
            })
        }
        _ => None,
    };
    let migrate_params = qmp.execute(r#"{"execute": "query-migrate-parameters"}"#)?;
    let driver = match cfg.gate {
        GateKind::Tc => Driver::Tc(Vec::new()),
        GateKind::Netlink => Driver::netlink()?,
        // Only the output trigger reads the queue's events.
        GateKind::Queue => Driver::queue(&cfg.vm_dir, matches!(cfg.policy, Policy::Output { .. }))?,
    };
    // The rig installs the gate and writes its log, then hands it over; a
    // node agent's supervisor writes its own (TASK-0164: nothing read back).
    let mut gate = match &cfg.serving {
        Some(s) if !cfg.gate_log.exists() && cfg.gate == GateKind::Queue => {
            Gate::create_queue(&s.node, crate::gate::LIMIT_BYTES, &cfg.gate_log, driver)?
        }
        _ => Gate::attach(&cfg.gate_log, driver)?,
    };
    if cfg.inflight > 1 {
        gate.set_in_flight(cfg.inflight)?;
    }
    // idle: the vCPU thread whose CPU time tells an idle guest.
    let vcpu = match cfg.policy {
        Policy::Idle { .. } => Some(vcpu_thread(
            &qmp.execute(r#"{"execute": "query-cpus-fast"}"#)?,
        )?),
        _ => None,
    };
    // TASK-0138, `--start sole`: a promoted node's primary has no standby
    // yet; it serves on under its term until a standby answers.
    let link = if cfg.start_sole {
        None
    } else {
        Some(connect_receiver(cfg.standby)?)
    };
    // TASK-0148: the queue's waterlevel, the in-flight batch's wait and the
    // replication socket's retransmission timer.
    let unacked: crate::waterlevel::Unacked = Default::default();
    let link_fd: crate::waterlevel::Link = Arc::new(
        link.as_ref()
            .map_or(-1, std::os::fd::AsRawFd::as_raw_fd)
            .into(),
    );
    if gate.is_queue() && cfg.waterlevel {
        let log = cfg.log.with_file_name("queue.log");
        crate::waterlevel::start(
            &cfg.vm_dir,
            &log,
            Arc::clone(&unacked),
            Arc::clone(&link_fd),
        )?;
    }
    // Two senders, each on its own thread and socket, sharing one
    // liveness query: a thread that waits for a CPU silences one
    // detector, not both. Both live in this process, so a stopped or
    // hung supervisor silences both (TASK-0110): that is a failure.
    // What the first heartbeats say, before the first session enters its phase.
    PHASE.set(if cfg.start_sole {
        Phase::Unprotected
    } else {
        Phase::Seeding
    });
    let planted = Arc::new(AtomicBool::new(false));
    if let Some(word) = cfg.plant().stdin_word() {
        watch_stdin(Arc::clone(&planted), word);
    }
    let fake_gone = (cfg.plant() == Plant::FalseQemuGone).then(|| Arc::clone(&planted));
    let fake_down = (cfg.plant() == Plant::FalseUplinkDown).then(|| Arc::clone(&planted));
    let _heartbeats = match cfg.heartbeat {
        Some((to, period)) => {
            let live = Arc::new(start_liveness(&cfg.vm_dir, period)?);
            // TASK-0132: on a dead client uplink both heartbeats say so.
            let stepped_down = match &cfg.uplink {
                Some(i) => Some(crate::uplink::watch(i, period, fake_down)?),
                None => None,
            };
            let first = start_heartbeat(
                "heartbeat",
                to,
                period,
                Arc::clone(&live),
                fake_gone.clone(),
                stepped_down.clone(),
            );
            let mut g = vec![first];
            if let Some(w) = cfg.witness_heartbeat {
                g.push(start_heartbeat(
                    "witness-heartbeat",
                    w,
                    period,
                    live,
                    fake_gone,
                    stepped_down,
                ));
            }
            g.into_iter().collect::<Result<Vec<_>>>()?
        }
        None => Vec::new(),
    };
    let mut log = Sink::create_new(&cfg.log)?;
    let uri = format!("file:{}", opt_path(&cfg.file)?);
    write!(
        log,
        "bennu-supervisor-log 1\nclock realtime\npolicy {:?}\ngate-driver {}\nplant {:?}\ncapture {:?}\nfuse {}\nuri {uri}\n\
         standby {}\nmigrate-parameters {}\n",
        cfg.policy,
        cfg.gate.word(),
        cfg.plant(),
        cfg.capture,
        cfg.fuse,
        cfg.standby,
        migrate_params.trim()
    )
    .map_err(|e| format!("supervisor log: {e}"))?;
    let crash_armed = Arc::new(AtomicBool::new(false));
    if cfg.crash_point.is_some() {
        watch_stdin(Arc::clone(&crash_armed), crashpoint::ARM);
    }

    // The term this primary serves under: the witness's sole grant moves
    // it (PRD decision 15), and a re-protected session goes on under it.
    let mut serving = cfg.serving.clone();
    // TASK-0138: when this primary went unprotected, until re-protected.
    let mut unprotected_since: Option<u64> = None;
    let (mut link, mut acks) = match link {
        Some(mut l) => {
            let mut a = BufReader::new(l.try_clone().map_err(|e| e.to_string())?);
            if let Some(s) = &cfg.serving {
                hello(&mut l, &mut a, s.term)?;
            }
            (l, a)
        }
        None => {
            let (s, retry) = cfg
                .serving
                .as_ref()
                .zip(cfg.reprotect)
                .expect("check_config: --start sole has --term and --reprotect-ms");
            enter(cfg, Some(s.term), Phase::Unprotected)?;
            writeln!(log, "{} sole-start term {}", now_ns(), s.term)
                .map_err(|e| format!("supervisor log: {e}"))?;
            say(&format!("unprotected {}", s.term))?;
            unprotected_since = Some(now_ns());
            let (l, a) = wait_for_standby(cfg.standby, s.term, retry, &mut log)?;
            link_fd.store(std::os::fd::AsRawFd::as_raw_fd(&l), Ordering::SeqCst);
            (l, a)
        }
    };
    // One session per standby: the first, then one per re-protection.
    // A delta rejoin's base: the first session's only (its standby holds
    // the old primary's RAM; a later one starts all zero).
    let mut seed_base = cfg.seed_base.as_deref();
    'session: loop {
        // A session seeds its standby first: protected from the seed's ack.
        enter(cfg, serving.as_ref().map(|s| s.term), Phase::Seeding)?;
        // TASK-0134: the QEMU may have cut for an earlier standby (this one's
        // file starts all zero). A delta rejoin keeps its tracked set instead.
        if fork.is_some() && seed_base.is_none() {
            if cfg.plant() == Plant::NoRestart {
                say("planted-no-restart")?;
            } else {
                restart(&mut qmp, &mut log)?;
            }
        }
        if let (Some(f), Capture::Cut { ram, .. }) = (fork.as_mut(), &cfg.capture)
            && cfg.live_seed > 0
        {
            let ram = File::open(ram).map_err(|e| format!("{}: {e}", ram.display()))?;
            let base = seed_base.map(crate::poc::read_index).transpose()?;
            let lost = live_seed(
                &mut qmp,
                &mut link,
                cfg.unprotected_after,
                &ram,
                base,
                f,
                &cfg.file,
                cfg.live_seed,
                cfg.plant() == Plant::SkipSeedPass,
                &mut log,
            )?;
            if let Some(why) = lost {
                // No generation on the standby yet; the sole path anyway,
                // so the lost standby can never be continued (TASK-0157).
                let s = serving
                    .as_ref()
                    .ok_or("unprotected-after without a lease")?;
                let term = standby_lost(s, &why, 0, cfg, &mut log)?;
                // A re-protection that failed in its seed: unprotected since
                // the earlier grant.
                unprotected_since.get_or_insert(now_ns());
                let water = (&*unacked, &*link_fd);
                (link, acks) = go_sole(
                    &mut gate,
                    &link,
                    cfg,
                    &mut serving,
                    term,
                    water,
                    None,
                    &mut log,
                )?;
                f.new_session();
                seed_base = None;
                continue 'session;
            }
        }
        let start = Instant::now();
        let mut tick = 0;
        let mut done = 0u64;
        let (mut last_cut, mut last_release) = (start, start);
        // PoC-G: started once the seed was acknowledged.
        let mut pipe: Option<Pipe> = None;
        // PoC-F: rounds run once the seed was cut (QEMU tracks from then on).
        let mut preship = cfg.preship.map(|(period, rounds)| Preship {
            period,
            rounds,
            file: cfg.file.with_extension("preship"),
            next: start + period,
            done: (0, 0, 0),
        });
        // The planted release-ahead fires once.
        let mut released_ahead = false;
        // The planted fused failure fires once.
        let mut failed_fused = false;
        // TASK-0135: the queue passes output until the cut it holds before
        // (the first; planted: the second), so a client is not held through
        // the seed, when no generation exists yet to fail over to.
        let hold_before = if cfg.plant() == Plant::LateHold { 1 } else { 0 };
        let mut holding = !gate.is_queue();
        loop {
            let w = match cfg.policy {
                Policy::Periodic { period } => {
                    let (next, skipped) = checkpoint::next_tick(tick, start.elapsed(), period);
                    tick = next;
                    let due = start + period * u32::try_from(tick).map_err(|e| e.to_string())?;
                    match pipe.as_mut() {
                        Some(p) => p.pump_until(&mut gate, due)?,
                        None => thread::sleep(due.saturating_duration_since(Instant::now())),
                    }
                    Wait {
                        trigger: if PHASE.get() == Phase::Seeding {
                            Trigger::Seed
                        } else {
                            Trigger::Tick
                        },
                        skipped,
                        held: None,
                    }
                }
                _ if PHASE.get() == Phase::Seeding => Wait {
                    trigger: Trigger::Seed,
                    skipped: 0,
                    held: None,
                },
                p => {
                    let epoch = gate.filling();
                    let mut round = |now: Instant| -> Result<Option<Instant>> {
                        let (Some(pre), Some(f)) = (preship.as_mut(), fork.as_mut()) else {
                            return Ok(None);
                        };
                        if now >= pre.next {
                            pre.round(&mut qmp, &mut link, f, epoch, &mut log)?;
                        }
                        Ok(Some(pre.next))
                    };
                    let waited = wait_for_cut(
                        &p,
                        &mut gate,
                        pipe.as_mut(),
                        vcpu,
                        last_cut,
                        last_release,
                        || cfg.plant() == Plant::BlindTrigger && planted.load(Ordering::SeqCst),
                        &mut round,
                    );
                    match waited {
                        // TASK-0169: a failed self-check degrades a primary serving
                        // under a witness: unprotected by its sole grant, reported.
                        // Not with batches pipelined (PoC-G): they would leave
                        // unlogged; that path ends, as a lost standby ends it.
                        Err(End::SelfCheck(why))
                            if cfg.unprotected_after.is_some()
                                && serving.is_some()
                                && pipe.is_none() =>
                        {
                            let s = serving.as_ref().ok_or("degraded without a lease")?;
                            let term = self_check_failed(s, &why, gate.filling(), cfg, &mut log)?;
                            // A planted blind trigger fires once.
                            planted.store(false, Ordering::SeqCst);
                            unprotected_since.get_or_insert(now_ns());
                            let water = (&*unacked, &*link_fd);
                            (link, acks) = go_sole(
                                &mut gate,
                                &link,
                                cfg,
                                &mut serving,
                                term,
                                water,
                                Some(&why),
                                &mut log,
                            )?;
                            if let Some(f) = fork.as_mut() {
                                f.new_session();
                            }
                            seed_base = None;
                            continue 'session;
                        }
                        r => r?,
                    }
                }
            };
            if !holding && done == hold_before {
                gate.hold()?;
                holding = true;
                if cfg.plant() == Plant::LateHold {
                    say(&format!("planted-late-hold {}", gate.filling()))?;
                }
            }
            let trigger_t = now_ns();
            let cpu0 = thread_cpu_ns()?;
            last_cut = Instant::now();
            let pre_done = preship.as_mut().map(|p| {
                p.next = last_cut + p.period;
                std::mem::take(&mut p.done)
            });
            // Latched before the stop: the cut that follows arming holds.
            let hold = cfg
                .crash_point
                .filter(|_| crash_armed.load(Ordering::SeqCst));
            let last = cfg.epochs.is_some_and(|n| done + 1 >= n);
            let reference = cfg.reference.as_deref().filter(|_| last);
            let plant_page = last && cfg.plant() == Plant::ClearDirtyBit;
            let fail_fused =
                cfg.plant() == Plant::FailFused && !failed_fused && planted.load(Ordering::SeqCst);
            failed_fused |= fail_fused;
            let (mut r, mut pages, mut batch) = match fork.as_mut() {
                None => {
                    let (r, p) = cut(&mut qmp, &mut gate, &uri, delta.as_mut(), reference)?;
                    (r, p, None)
                }
                Some(f) => {
                    let plants = ForkPlants {
                        clear_page: plant_page,
                        dev_field: cfg.plant() == Plant::DevField,
                        dev_delta_base: cfg.plant() == Plant::DevDeltaBase,
                        fail_fused,
                        drop_vq: cfg.plant() == Plant::DropVq,
                        reship_rom_byte: cfg.plant() == Plant::ReshipRomByte,
                    };
                    let keep = Keep {
                        reference,
                        dev: cfg.keep_dev.as_deref(),
                        ram: cfg.keep_ram.as_deref(),
                    };
                    let (r, b) = cut_fork(
                        &mut qmp,
                        &mut gate,
                        &cfg.file,
                        f,
                        PHASE.get() == Phase::Seeding,
                        plants,
                        keep,
                        hold,
                    )?;
                    (r, Vec::new(), Some(b))
                }
            };
            // Read once the guest is stopped: a frame produced after arming
            // belongs to this epoch or a later one, so it is never shipped.
            let armed = planted.load(Ordering::SeqCst);
            let early = armed && cfg.plant() == Plant::EarlyRelease;
            let stall = armed && cfg.plant() == Plant::StallMidShip;
            let ahead = armed && cfg.plant() == Plant::ReleaseAhead && !released_ahead;
            r.skipped = w.skipped;
            if let Some((rounds, pages, bytes)) = pre_done {
                (r.pre_rounds, r.pre_pages, r.pre_bytes) = (Some(rounds), Some(pages), Some(bytes));
            }
            r.trigger = Some(w.trigger.word().to_string());
            r.trigger_t = Some(trigger_t);
            r.held = w.held;
            if delta.is_none() && fork.is_none() {
                r.bytes = file_len(&cfg.file)?;
            }
            if last && cfg.plant() == Plant::DropPage {
                let p = pages
                    .pop()
                    .ok_or("plant void: the last batch has no changed page to drop")?;
                say(&format!("dropped-page {:#x}", p * delta::PAGE as u64))?;
            }
            if let (Some(p), Some(f), Some(b)) = (pipe.as_mut(), fork.as_mut(), &mut batch) {
                // PoC-G: ship and go on; the ack releases it later.
                r.bytes = (b.header.line().len() + b.payload.len()) as u64;
                r.encoded_t = Some(now_ns());
                link.write_all(b.header.line().as_bytes())
                    .and_then(|()| link.write_all(&b.payload))
                    .map_err(|e| format!("ship batch {}: {e}", r.epoch))?;
                r.shipped_t = Some(now_ns());
                f.parent = r.epoch;
                f.older_dev = f.held_dev.replace(std::mem::take(&mut b.dev));
                f.buf = std::mem::take(&mut b.payload);
                // The supervisor's own CPU for the cut, encode and send; the
                // release comes later, on the ack.
                r.cpu_us = Some(thread_cpu_ns()?.saturating_sub(cpu0) / 1000);
                let epoch = r.epoch;
                p.inflight.push_back(r);
                say(&format!("sent {epoch} inflight {}", p.inflight.len()))?;
                p.pump(&mut gate, Duration::ZERO)?;
                // Squash-on-queue: no cut while K are in flight.
                while p.full() {
                    p.pump(&mut gate, ACK_WAIT)?;
                }
                last_release = Instant::now();
                done += 1;
                continue;
            }
            if early {
                // Planted: the epoch's output leaves now; the state that
                // produced it is never shipped.
                r.released_t = now_ns();
                gate.release(r.epoch)?;
                last_release = Instant::now();
            } else {
                match (delta.as_mut(), fork.as_mut(), &mut batch) {
                    (Some(d), _, _) => {
                        let blob = std::fs::read(&cfg.file)
                            .map_err(|e| format!("{}: {e}", cfg.file.display()))?;
                        keep_dev_state(cfg.keep_dev.as_deref(), r.epoch, &blob)?;
                        ship_delta(&mut link, &mut acks, &blob, d, &pages, &mut r, stall)?;
                    }
                    (None, Some(f), Some(b)) => {
                        r.bytes = (b.header.line().len() + b.payload.len()) as u64;
                        r.encoded_t = Some(now_ns());
                        if cfg.plant() == Plant::ReleaseOnSend {
                            // Planted: out before the ack; the ack still marks.
                            r.released_t = now_ns();
                            gate.release(r.epoch)?;
                            say(&format!("planted-release-on-send {}", r.epoch))?;
                        }
                        unacked.store(now_ns(), Ordering::SeqCst);
                        let epoch = r.epoch;
                        let mut granted = None;
                        let mut ask = |waited: Duration| {
                            let s = serving
                                .as_ref()
                                .ok_or("unprotected-after without a lease")?;
                            granted = ask_sole(s, epoch, waited, cfg.plant(), &mut log)?;
                            Ok(granted.is_some())
                        };
                        let seed_bytes = if PHASE.get() == Phase::Seeding {
                            b.payload.len()
                        } else {
                            0
                        };
                        let late = cfg.unprotected_after.map(|bound| Late {
                            bound: bound + seed_allowance(seed_bytes),
                            ask: &mut ask,
                        });
                        let shipped = send_batch(
                            &mut link, &mut acks, &b.header, &b.payload, &mut r, stall, hold, late,
                        )?;
                        if let Shipped::Lost(why) = &shipped {
                            let s = serving
                                .as_ref()
                                .ok_or("unprotected-after without a lease")?;
                            granted = Some(standby_lost(s, why, epoch, cfg, &mut log)?);
                        }
                        if let (Shipped::Sole | Shipped::Lost(_), Some(term)) = (shipped, granted) {
                            unprotected_since.get_or_insert(now_ns());
                            let water = (&*unacked, &*link_fd);
                            (link, acks) = go_sole(
                                &mut gate,
                                &link,
                                cfg,
                                &mut serving,
                                term,
                                water,
                                None,
                                &mut log,
                            )?;
                            f.new_session();
                            seed_base = None;
                            continue 'session;
                        }
                        unacked.store(0, Ordering::SeqCst);
                        f.parent = r.epoch;
                        f.older_dev = f.held_dev.replace(std::mem::take(&mut b.dev));
                        f.buf = std::mem::take(&mut b.payload);
                    }
                    _ => ship(&mut link, &mut acks, &cfg.file, &mut r)?,
                }
                gate.mark(Mark::Ack, r.epoch)?;
                if let (Some(CrashPoint::AfterAck), Some(b)) = (hold, &batch) {
                    hold_at(CrashPoint::AfterAck, r.epoch, b.header.parent)?;
                }
                if ahead {
                    // The rig releases the client now; its reply is held in
                    // the filling epoch before the planted release lets it out.
                    say(&format!("release-ahead-wait {}", r.epoch))?;
                    wait_held_filling(&mut gate, PLANT_WAIT)?;
                }
                if cfg.plant() != Plant::ReleaseOnSend {
                    // TASK-0158: cut capture, one batch in flight (the path that
                    // goes sole); measured to the release, not to the ack.
                    if let (Some(s), Some(_), Some(sent)) = (&serving, &batch, r.encoded_t)
                        && cfg.plant() != Plant::ReleaseOnAnyAck
                    {
                        let waited = Duration::from_nanos(now_ns().saturating_sub(sent));
                        still_holder(s, r.epoch, waited, cfg, &mut log)?;
                    }
                    r.released_t = now_ns();
                    gate.release_planted(r.epoch, ahead)?;
                    r.release_us = Some((now_ns() - r.released_t) / 1000);
                }
                last_release = Instant::now();
                if ahead {
                    released_ahead = true;
                    say(&format!("planted-release-ahead {}", r.epoch))?;
                }
            }
            r.cpu_us = Some(thread_cpu_ns()?.saturating_sub(cpu0) / 1000);
            log.write_all(r.line().as_bytes())
                .and_then(|()| log.flush())
                .map_err(|e| format!("supervisor log: {e}"))?;
            if let Some(t) = r.acked_t {
                note_acked(cfg, serving.as_ref().map(|s| s.term), r.epoch, t)?;
            }
            if batch.as_ref().is_some_and(|b| b.carries_victim) && !early {
                say(&format!("victim-shipped {}", r.epoch))?;
            }
            if let Some(b) = &batch
                && !b.missed.is_empty()
            {
                // The batch is shipped and logged, so the oracle can still
                // compare the standby; outside the plants this ends the run.
                for &p in &b.missed {
                    say(&format!("missed-page {:#x}", p * delta::PAGE as u64))?;
                }
                if !matches!(
                    cfg.plant(),
                    Plant::ClearDirtyBit
                        | Plant::FailAfterClear
                        | Plant::SkipSeedPass
                        | Plant::NoRestart
                ) {
                    return Err(format!(
                        "cross-check: epoch {}: {} page(s) changed since the last cut but not \
                         reported dirty: {}",
                        r.epoch,
                        b.missed.len(),
                        delta::describe(&b.missed, 20)
                    )
                    .into());
                }
            }
            if PHASE.get() == Phase::Seeding && !early {
                if cfg.inflight > 1 {
                    pipe = Some(Pipe::start(
                        cfg.inflight,
                        &link,
                        &log,
                        cfg.plant() == Plant::ReleaseNext,
                    )?);
                }
                enter(cfg, serving.as_ref().map(|s| s.term), Phase::Protected)?;
                match unprotected_since.take() {
                    None => say(&format!("ready {}", r.epoch))?,
                    Some(t0) => {
                        // TASK-0138: protected again under the current term.
                        let term = serving.as_ref().map_or(0, |s| s.term);
                        let ms = (r.released_t.saturating_sub(t0)) / 1_000_000;
                        writeln!(
                            log,
                            "{} reprotected term {term} epoch {} unprotected-ms {ms}",
                            now_ns(),
                            r.epoch
                        )
                        .map_err(|e| format!("supervisor log: {e}"))?;
                        say(&format!(
                            "reprotected {term} epoch {} unprotected-ms {ms}",
                            r.epoch
                        ))?;
                    }
                }
            }
            done += 1;
            if last {
                say(&format!("done {}", r.epoch))?;
                return Ok(());
            }
        }
    }
}

/// While epochs are in flight, the wait for the next cut wakes at least
/// this often to release acknowledged ones: adds up to this to the hold.
const ACK_POLL: Duration = Duration::from_millis(1);
/// Wake period of the wait for a free slot; it waits as long as it takes
/// (as K=1 waits for its one ack: no unprotected mode).
const ACK_WAIT: Duration = Duration::from_secs(1);

/// PoC-G (`--inflight` K above 1): batches shipped without waiting for
/// their ack. A thread reads the standby's acks into a channel; the main
/// thread handles them whenever it waits (for the next cut, or for a slot
/// while K are in flight), so the gate and QMP stay single-threaded. Acks
/// come in order (the standby applies strictly in parent order), and each
/// releases its own epoch.
///
/// Squash-on-queue: while K are in flight no cut is taken, so output and
/// dirty pages of what would have been several cuts gather in the one
/// filling epoch and its dirty bitmap, shipped as one batch once a slot
/// frees. No batch is ever queued or merged in the supervisor.
struct Pipe {
    k: usize,
    acks: std::sync::mpsc::Receiver<Result<u64>>,
    /// Shipped and unacknowledged, oldest first; logged once released.
    inflight: std::collections::VecDeque<EpochRecord>,
    log: Sink,
    /// `--plant release-next`.
    release_next: bool,
    /// The newest epoch released (a planted release may run ahead).
    released_through: u64,
}

impl Pipe {
    /// Start reading acks from `link` (after the seed, whose ack the
    /// synchronous path read: nothing else is buffered on the stream).
    fn start(k: u64, link: &TcpStream, log: &Sink, release_next: bool) -> Result<Pipe> {
        let stream = link.try_clone().map_err(|e| format!("ack reader: {e}"))?;
        let (tx, acks) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut r = BufReader::new(stream);
            loop {
                let mut line = String::new();
                let got = match r.read_line(&mut line) {
                    Ok(0) => Err("ack reader: the standby closed the link".to_string()),
                    Ok(_) => parse_ack(&line),
                    Err(e) => Err(format!("ack reader: {e}")),
                };
                let end = got.is_err();
                if tx.send(got).is_err() || end {
                    return;
                }
            }
        });
        Ok(Pipe {
            k: usize::try_from(k).map_err(|e| e.to_string())?,
            acks,
            inflight: std::collections::VecDeque::new(),
            log: log
                .try_clone()
                .map_err(|e| format!("supervisor log: {e}"))?,
            release_next,
            released_through: 0,
        })
    }

    fn full(&self) -> bool {
        self.inflight.len() >= self.k
    }

    /// Handle the acks that arrive within `wait` (zero: those already
    /// there). Returns whether any epoch was released.
    fn pump(&mut self, gate: &mut Gate, wait: Duration) -> Result<bool> {
        use std::sync::mpsc::RecvTimeoutError;
        let first = if wait.is_zero() {
            self.acks.try_recv().ok()
        } else {
            match self.acks.recv_timeout(wait) {
                Ok(a) => Some(a),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("ack reader ended".into());
                }
            }
        };
        let Some(first) = first else {
            return Ok(false);
        };
        self.on_ack(gate, first?)?;
        while let Ok(a) = self.acks.try_recv() {
            self.on_ack(gate, a?)?;
        }
        Ok(true)
    }

    /// Wait until `due`, handling acks meanwhile.
    fn pump_until(&mut self, gate: &mut Gate, due: Instant) -> Result<()> {
        loop {
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            self.pump(gate, left)?;
        }
    }

    fn on_ack(&mut self, gate: &mut Gate, epoch: u64) -> Result<()> {
        let mut r = self
            .inflight
            .pop_front()
            .ok_or_else(|| format!("ack of batch {epoch} with nothing in flight"))?;
        if r.epoch != epoch {
            return Err(format!(
                "ack of batch {epoch}, but the oldest in flight is {}",
                r.epoch
            ));
        }
        r.acked_t = Some(now_ns());
        gate.mark(Mark::Ack, epoch)?;
        if self.released_through < epoch {
            r.released_t = now_ns();
            gate.release(epoch)?;
            r.release_us = Some((now_ns() - r.released_t) / 1000);
            self.released_through = epoch;
        }
        if crate::PLANTS
            && self.release_next
            && let Some(next) = self.inflight.front_mut()
            && self.released_through < next.epoch
        {
            // Planted: E+1 leaves on the ack of E.
            next.released_t = now_ns();
            gate.release(next.epoch)?;
            self.released_through = next.epoch;
            say(&format!("planted-release-next {}", next.epoch))?;
        }
        self.log
            .write_all(r.line().as_bytes())
            .and_then(|()| self.log.flush())
            .map_err(|e| format!("supervisor log: {e}"))
    }
}

/// The epoch of a `committed <E>` ack line.
fn parse_ack(line: &str) -> Result<u64> {
    line.trim_end()
        .strip_prefix("committed ")
        .and_then(|e| e.parse().ok())
        .ok_or_else(|| format!("batch ack: want 'committed <E>', got '{}'", line.trim_end()))
}

/// Why and how the supervisor stopped waiting for the next cut.
struct Wait {
    trigger: Trigger,
    /// periodic: ticks skipped while the previous epoch was busy.
    skipped: u64,
    /// output: frames the trigger saw held.
    held: Option<u64>,
}

/// Observe until `policy` says cut (not for periodic, which sleeps to its
/// tick). Under `output` every observation reads the gate's backlog; a
/// stall watchdog reads the same backlog for itself (the trigger's view is
/// blinded by the planted `blind-trigger`, the watchdog's is not): frames
/// held for [`policy::STALL`] without a cut print `stalled-epoch` and end
/// the run with an error. Under `idle` each window reads the vCPU thread's
/// CPU time (`/proc/<tid>/schedstat`).
#[allow(clippy::too_many_arguments)]
fn wait_for_cut(
    p: &Policy,
    gate: &mut Gate,
    pipe: Option<&mut Pipe>,
    vcpu: Option<u64>,
    last_cut: Instant,
    last_release: Instant,
    blind: impl Fn() -> bool,
    round: &mut dyn FnMut(Instant) -> Result<Option<Instant>>,
) -> Ended<Wait> {
    if gate.is_queue()
        && let Policy::Output { .. } = p
    {
        return wait_for_output_event(p, gate, pipe, last_cut, last_release, blind, round);
    }
    let schedstat = vcpu.map(|tid| format!("/proc/{tid}/schedstat"));
    let cpu_ns = |path: &str| -> Result<u64> {
        policy::parse_schedstat(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?)
    };
    let mut prev = match &schedstat {
        Some(s) => Some((Instant::now(), cpu_ns(s)?)),
        None => None,
    };
    let mut held_since: Option<Instant> = None;
    let poll = match p {
        Policy::Idle { .. } => policy::IDLE_WINDOW,
        _ => policy::POLL,
    };
    loop {
        let now = Instant::now();
        let mut o = Obs {
            since_cut: now - last_cut,
            since_release: now - last_release,
            ..Obs::default()
        };
        if let Policy::Output { .. } = p {
            let real = gate.stats()?.backlog_pkts;
            o.held = if blind() { 0 } else { real };
            if real == 0 {
                held_since = None;
            } else {
                let since = *held_since.get_or_insert(now);
                if now - since >= policy::STALL {
                    let epoch = gate.filling();
                    let ms = (now - since).as_millis();
                    say(&format!("stalled-epoch {epoch} frames {real} held-ms {ms}"))?;
                    return Err(End::SelfCheck(format!(
                        "stalled epoch {epoch}: the gate has held {real} frame(s) for {ms} ms \
                         and the output trigger did not cut (trigger saw {} held)",
                        o.held
                    )));
                }
            }
        }
        if let (Some(s), Some((t0, c0))) = (&schedstat, prev) {
            let c = cpu_ns(s)?;
            let wall = now - t0;
            // A window too short to judge counts as busy.
            o.busy_pct = if wall < poll / 2 {
                100
            } else {
                policy::busy_pct(Duration::from_nanos(c.saturating_sub(c0)), wall)
            };
            prev = Some((now, c));
        }
        if let Some(trigger) = policy::decide(p, &o) {
            let held = matches!(p, Policy::Output { .. }).then_some(o.held);
            return Ok(Wait {
                trigger,
                skipped: 0,
                held,
            });
        }
        thread::sleep(poll);
    }
}

/// The planted release-ahead: wait until the queue holds a frame of the
/// filling epoch, at most `timeout`.
fn wait_held_filling(gate: &mut Gate, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while gate.held_filling()? == 0 {
        if Instant::now() > deadline {
            return Err(format!(
                "plant void: nothing held in epoch {} within {timeout:?}",
                gate.filling()
            ));
        }
        thread::sleep(policy::POLL);
    }
    Ok(())
}

/// `output` behind the queue: cut once QEMU reports output held in the
/// filling epoch (`X_BENNU_OUTPUT_HELD`; events of epochs already cut are
/// stale), not before `min_gap` after the last release. The stall
/// watchdog asks the queue itself every [`WATCH`]: frames of the filling
/// epoch held for [`policy::STALL`] without a cut print `stalled-epoch`
/// and end the run. The planted `blind-trigger` drops the events.
/// `round(now)` runs a PoC-F pre-ship round if one is due and says when
/// the next one is (`None`: no rounds); it runs only while no cut is due.
fn wait_for_output_event(
    p: &Policy,
    gate: &mut Gate,
    mut pipe: Option<&mut Pipe>,
    last_cut: Instant,
    last_release: Instant,
    blind: impl Fn() -> bool,
    round: &mut dyn FnMut(Instant) -> Result<Option<Instant>>,
) -> Ended<Wait> {
    let mut seen = false;
    let mut held_since: Option<Instant> = None;
    // The first watch is one period out: an OUTPUT_HELD already queued is
    // read and cut on without a queue query ahead of it.
    let mut next_watch = Instant::now() + WATCH;
    loop {
        let now = Instant::now();
        if now >= next_watch {
            let real = gate.held_filling()?;
            if real == 0 {
                held_since = None;
            } else {
                let since = *held_since.get_or_insert(now);
                if now - since >= policy::STALL {
                    let epoch = gate.filling();
                    let ms = (now - since).as_millis();
                    say(&format!("stalled-epoch {epoch} frames {real} held-ms {ms}"))?;
                    return Err(End::SelfCheck(format!(
                        "stalled epoch {epoch}: the queue has held {real} frame(s) for {ms} ms \
                         and the output trigger did not cut (trigger saw {})",
                        if seen {
                            "the held event"
                        } else {
                            "no held event"
                        }
                    )));
                }
            }
            next_watch = now + WATCH;
        }
        let o = Obs {
            since_cut: now - last_cut,
            since_release: now - last_release,
            held: u64::from(seen),
            ..Obs::default()
        };
        if let Some(trigger) = policy::decide(p, &o) {
            return Ok(Wait {
                trigger,
                skipped: 0,
                held: Some(o.held),
            });
        }
        let wait = if seen {
            // Held, but inside min_gap: wake when it has passed.
            policy::POLL
        } else {
            let watch = next_watch.saturating_duration_since(Instant::now());
            // output-bg: wake in time for the background cut.
            let wait =
                policy::background_due(p, last_cut.elapsed()).map_or(watch, |d| watch.min(d));
            // PoC-F: and for the next pre-ship round.
            match round(Instant::now())? {
                Some(next) => wait.min(next.saturating_duration_since(Instant::now())),
                None => wait,
            }
        };
        // PoC-G: release what was acknowledged meanwhile.
        let wait = match pipe.as_deref_mut() {
            Some(pp) => {
                pp.pump(gate, Duration::ZERO)?;
                if pp.inflight.is_empty() {
                    wait
                } else {
                    wait.min(ACK_POLL)
                }
            }
            None => wait,
        };
        match gate.held_event(wait)? {
            Some(e) if e == gate.filling() => seen |= !blind(),
            Some(e) if e > gate.filling() => {
                return Err(format!(
                    "X_BENNU_OUTPUT_HELD for epoch {e}, ahead of the filling epoch {}",
                    gate.filling()
                )
                .into());
            }
            _ => {}
        }
    }
}

/// Stop, block, save (the whole machine, or device state while the
/// changed pages are found), resume. With `reference` (delta), copy the
/// whole RAM there while the guest is stopped. Returns the epoch's record
/// so far and, in delta mode, the changed pages.
fn cut(
    qmp: &mut Qmp,
    gate: &mut Gate,
    uri: &str,
    delta: Option<&mut Delta>,
    reference: Option<&Path>,
) -> Result<(EpochRecord, Vec<u64>)> {
    let epoch = gate.filling();
    let stop_t = now_ns();
    qmp.execute(r#"{"execute": "stop"}"#)?;
    let stopped_t = now_ns();
    gate.mark(Mark::Stop, epoch)?;
    let blocked = gate.block()?;
    if blocked != epoch {
        return Err(format!("gate closed epoch {blocked}, expected {epoch}"));
    }
    let blocked_t = now_ns();
    if let (Some(p), Some(d)) = (reference, delta.as_deref()) {
        std::fs::write(p, d.live.as_slice()).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let (migrate_t, completed_t, done, compared) = thread::scope(|s| -> Result<_> {
        // The guest is stopped from here to cont: its RAM holds still.
        let compare = delta.map(|d| {
            s.spawn(move || {
                let t0 = now_ns();
                let pages = delta::sync_changed(d.live.as_slice(), &mut d.shadow, COMPARE_THREADS);
                (t0, now_ns(), pages)
            })
        });
        let migrate_t = now_ns();
        let saved = qmp
            .execute(&format!(
                r#"{{"execute": "migrate", "arguments": {{"uri": "{uri}"}}}}"#
            ))
            .and_then(|_| wait_migrated(qmp, uri));
        let compared = compare
            .map(|h| h.join().map_err(|_| "page compare panicked".to_string()))
            .transpose()?;
        let (completed_t, done) = saved?;
        Ok((migrate_t, completed_t, done, compared))
    })?;
    let cont_t = gate.mark(Mark::Cont, epoch)?;
    qmp.execute(r#"{"execute": "cont"}"#)?;
    let resumed_t = now_ns();
    let (compare_t, compared_t, pages) = match compared {
        Some((a, b, p)) => (Some(a), Some(b), p),
        None => (None, None, Vec::new()),
    };
    Ok((
        EpochRecord {
            epoch,
            stop_t,
            stopped_t,
            blocked_t,
            migrate_t,
            completed_t,
            cont_t,
            resumed_t,
            qemu_total_ms: qmp::field_u64(&done, "total-time")?,
            qemu_downtime_ms: qmp::field_u64(&done, "downtime")?,
            compare_t,
            compared_t,
            pages: compare_t.map(|_| pages.len() as u64),
            ..EpochRecord::default()
        },
        pages,
    ))
}
/// PoC-C cut: stop, `x-bennu-cut` (device state, then the final dirty
/// sync, then the dirty pages, all into `file`), cont. With the
/// cross-check the page compare (read-only) runs while QEMU cuts (both
/// only read guest RAM, which holds still until cont); once the batch is
/// sealed it is applied to the shadow, which so models the standby. With
/// `reference`, the whole RAM is copied there first and the device state
/// goes to `<reference>.dev`. `plants.clear_page`: QEMU drops the dirty
/// bit of the highest changed page (`planted-clear <gpa>`);
/// `plants.dev_field`: [`DEV_FIELD`] is changed after `keep_dev` kept the
/// device state and before the seal; `plants.dev_delta_base`: the device
/// state is encoded against the grandparent's (`planted-dev-delta-base
/// <E>`). `keep.ram`: a plain copy of RAM as `<dir>/<epoch>.ram`,
/// dropping the one two epochs back. `hold` ([`CrashPoint::MidCut`]):
/// park once the cut is in memory, the guest still stopped and nothing
/// sent.
///
/// Fused: when nothing needs the guest held between the cut and cont
/// (no cross-check, reference, RAM copy, crash point or cut plant) and
/// the queue is the gate, one `x-bennu-cut` with `resume` stops, cuts and
/// resumes inside QEMU, and reports when the VM stopped and resumed.
/// The vmdesc (the stream's JSON description) is asked for only when the
/// device state is kept for a compare (`keep.dev`, `reference`) or a plant
/// parses it.
///
/// The device state ships as a delta against the parent's
/// ([`devdelta`]), raw for the seed or when its length changed; the
/// header carries the whole state's CRC-32C.
///
/// A failed `x-bennu-cut` is retried once in the same stopped window
/// (a failed fused cut leaves the VM stopped), so the batch of epoch E
/// covers E and the gate keeps one closed epoch (a second `block` before
/// the release would break `sch_plug`'s count). Behind the queue there is
/// no block before the cut: a successful `x-bennu-cut` closes the epoch
/// itself (`queue-epoch`), once. QEMU re-marks the dirty bits a failed
/// cut had cleared. The planted fault (`--plant fail-after-clear`) fails
/// the first cut after the seed whose compare shows the victim page
/// changed (`planted-fail <E>`); the compare then runs before the cut
/// instead of beside it.
/// `plants.fail_fused` (`--plant fail-fused`): the fused cut itself fails
/// the same way (`planted-fail-fused <E>`), and the retry is unfused.
#[allow(clippy::too_many_arguments)]
fn cut_fork(
    qmp: &mut Qmp,
    gate: &mut Gate,
    file: &Path,
    f: &mut Fork,
    seed: bool,
    plants: ForkPlants,
    keep: Keep,
    hold: Option<CrashPoint>,
) -> Result<(EpochRecord, ForkBatch)> {
    let reference = keep.reference;
    // Each plant read tests crate::PLANTS first, a constant, so without
    // plants the branches go already in MIR (a struct on the stack would
    // keep them as dead code).
    let plant = crate::PLANTS && plants.clear_page;
    let epoch = gate.filling();
    let fail_planted = crate::PLANTS && f.fail_victim.is_some() && !seed;
    let fused = f.fuse
        && gate.is_queue()
        && !f.cross_check
        && reference.is_none()
        && keep.ram.is_none()
        && hold.is_none()
        && !plant
        && !fail_planted;
    if crate::PLANTS && plants.fail_fused && !fused {
        return Err(format!(
            "plant void: epoch {epoch}: --plant fail-fused armed on a cut that is not fused"
        ));
    }
    let stop_t = now_ns();
    let mut stopped_t = stop_t;
    if fused {
        gate.mark(Mark::Stop, epoch)?;
    } else {
        qmp.execute(r#"{"execute": "stop"}"#)?;
        stopped_t = now_ns();
        gate.mark(Mark::Stop, epoch)?;
    }
    let mut blocked_t = 0;
    if !gate.is_queue() {
        let blocked = gate.block()?;
        if blocked != epoch {
            return Err(format!("gate closed epoch {blocked}, expected {epoch}"));
        }
        blocked_t = now_ns();
    }
    if let Some(p) = reference {
        std::fs::write(p, f.live.as_slice()).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    if let Some(dir) = keep.ram {
        keep_ram_copy(dir, epoch, f.live.as_slice())?;
    }
    let plant_page = if plant {
        let shadow = f
            .shadow
            .as_deref()
            .filter(|_| f.cross_check)
            .ok_or("--plant clear-dirty-bit needs --capture cut-checked")?;
        Some(
            delta::highest_changed(f.live.as_slice(), shadow)
                .ok_or("plant void: no page changed at the last cut")?,
        )
    } else {
        None
    };
    let mut args = format!(r#""filename": "{}""#, opt_path(file)?);
    if seed {
        // The standby's non-shared blocks (ROMs) start empty: the seed
        // carries them, once. Its RAM file starts all zero, unless live
        // seed passes wrote it: then a page that became zero must ship.
        args.push_str(r#", "blocks": true"#);
        if !f.live_seeded {
            args.push_str(r#", "skip-zero": true"#);
        }
    }
    if keep.dev.is_none() && reference.is_none() && !(crate::PLANTS && plants.dev_field) {
        args.push_str(r#", "vmdesc": false"#);
    }
    if let Some(p) = plant_page {
        args.push_str(&format!(
            r#", "plant-clear-page": {}"#,
            p * delta::PAGE as u64
        ));
    }
    if f.frames {
        args.push_str(r#", "frames": true"#);
    }
    if crate::PLANTS && plants.drop_vq {
        args.push_str(&format!(r#", "plant-drop-vq": {DROP_VQ}"#));
        say(&format!("planted-drop-vq {DROP_VQ} epoch {epoch}"))?;
    }
    let cut_cmd =
        |extra: &str| format!(r#"{{"execute": "x-bennu-cut", "arguments": {{{args}{extra}}}}}"#);
    let live = f.live.as_slice();
    let compare = |sh: &[u8]| {
        let t0 = now_ns();
        let pages = delta::changed(live, sh, COMPARE_THREADS);
        (t0, now_ns(), pages)
    };
    // The planted fault waits for the cut whose epoch wrote the victim,
    // after the seed (which carries every page the guest wrote at boot).
    // The compare runs with the cross-check only (an xlz4 shadow is a base).
    let checked = f.shadow.as_deref().filter(|_| f.cross_check);
    let (early, fail) = match (f.fail_victim, checked) {
        (Some(v), Some(sh)) if !seed => {
            let c = compare(sh);
            let hit = c.2.binary_search(&v).is_ok();
            (Some(c), crate::PLANTS && hit)
        }
        _ => (None, false),
    };
    let (migrate_t, completed_t, first, compared) = thread::scope(|s| -> Result<_> {
        let concurrent = match (&early, checked) {
            (None, Some(sh)) => Some(s.spawn(move || compare(sh))),
            _ => None,
        };
        let migrate_t = now_ns();
        let extra = match (fail, fused, (crate::PLANTS && plants.fail_fused)) {
            (true, _, _) => r#", "plant-fail-after-clear": true"#,
            (false, true, true) => r#", "resume": true, "plant-fail-after-clear": true"#,
            (false, true, false) => r#", "resume": true"#,
            (false, false, _) => "",
        };
        let first = qmp.execute_unbounded(&cut_cmd(extra));
        let completed_t = now_ns();
        let compared = match concurrent {
            Some(h) => Some(h.join().map_err(|_| "page compare panicked".to_string())?),
            None => early,
        };
        Ok((migrate_t, completed_t, first, compared))
    })?;
    // Whether the VM runs again: a fused cut that succeeded resumed it.
    let mut resumed = false;
    // Whether this cut sends `cont` (it stopped the VM, or a retry found
    // it stopped by its own failed fused cut).
    let mut cont = true;
    let (reply, completed_t) = match first {
        Ok(r) if !fail && !(crate::PLANTS && plants.fail_fused) => {
            resumed = fused;
            (r, completed_t)
        }
        Ok(r) => {
            return Err(format!(
                "plant void: x-bennu-cut did not fail as planted: {r}"
            ));
        }
        Err(e) => {
            if fail {
                f.fail_victim = None;
                say(&format!("planted-fail {epoch}"))?;
            }
            if crate::PLANTS && plants.fail_fused {
                say(&format!("planted-fail-fused {epoch}"))?;
            }
            let (r, after) = retry_cut(qmp, epoch, fused && !fail, &cut_cmd, &e)?;
            match after {
                After::Resumed => resumed = true,
                After::Cont => {}
                After::Stopped => cont = false,
            }
            (r, now_ns())
        }
    };
    if resumed {
        stopped_t = qmp::field_u64(&reply, "stopped-t")?;
    }
    // Behind the queue the epoch is the one x-bennu-cut closed (no block
    // step: it closed it while it cut); the batch and the log name it.
    let epoch = if gate.is_queue() {
        let closed = qmp::field_u64(&reply, "queue-epoch")?;
        gate.closed_by_cut(closed)?;
        blocked_t = stopped_t;
        closed
    } else {
        epoch
    };
    if hold == Some(CrashPoint::MidCut) {
        hold_at(CrashPoint::MidCut, epoch, f.parent)?;
    }
    let (cont_t, resumed_t) = if resumed {
        gate.mark(Mark::Cont, epoch)?;
        (qmp::field_u64(&reply, "cont-t")?, completed_t)
    } else if cont {
        let cont_t = gate.mark(Mark::Cont, epoch)?;
        qmp.execute(r#"{"execute": "cont"}"#)?;
        (cont_t, now_ns())
    } else {
        // The cut window ends; the VM stays as its owner left it.
        let t = gate.mark(Mark::Cont, epoch)?;
        (t, t)
    };
    if let Some(p) = plant_page {
        if qmp::field(&reply, "plant-cleared")? != "true" {
            return Err(format!(
                "plant void: page {:#x} was not dirty at the cut: {reply}",
                p * delta::PAGE as u64
            ));
        }
        say(&format!("planted-clear {:#x}", p * delta::PAGE as u64))?;
    }
    let n = |k: &str| qmp::field_u64(&reply, k);
    if !seed && n("blocks")? > 0 {
        // A guest reset rewrote a non-shared block: QEMU shipped them all
        // again, and the standby replaces its copy (TASK-0056).
        say(&format!("reshipped-blocks {epoch} {}", n("blocks")?))?;
    }
    // QEMU stamps these only on a cut that stopped and resumed the VM.
    let stamp = |k: &str| resumed.then(|| n(k)).transpose();
    // The cut is the file's first bytes, as long as the reply's sizes say
    // (QEMU writes it from offset 0 and leaves a longer file's tail),
    // read into the buffer of the batch before.
    let size = |k: &str| n(k).and_then(|v| usize::try_from(v).map_err(|e| e.to_string()));
    let blob_at = size("pages")? * (8 + delta::PAGE) + size("blocks")? + size("frames")?;
    let mut payload = std::mem::take(&mut f.buf);
    payload.resize(blob_at + size("blob")?, 0);
    File::open(file)
        .and_then(|mut c| c.read_exact(&mut payload))
        .map_err(|e| format!("{}: {} bytes: {e}", file.display(), payload.len()))?;
    let dev = payload.split_off(blob_at);
    if crate::PLANTS && plants.reship_rom_byte && !seed && n("blocks")? > 0 {
        // The blocks section ends where the frames (or the device state)
        // begin; its last byte is the last block's last.
        let at = blob_at - size("frames")? - 1;
        payload[at] ^= 0xff;
        say(&format!("planted-reship-rom-byte {epoch}"))?;
    }
    keep_dev_state(keep.dev, epoch, &dev)?;
    let mut dev = dev;
    if crate::PLANTS && plants.dev_field {
        let at = dev_field_offset(&dev)?;
        dev[at] ^= DEV_FIELD_XOR;
        say(&format!("planted-dev-field {DEV_FIELD} epoch {epoch}"))?;
    }
    // The plant only bites where the grandparent's state differs from the
    // parent's (a quiet guest cut periodically often repeats it): a delta
    // against an equal base rebuilds the right state. Nor where the delta
    // against the grandparent's cannot be encoded (another length, or not
    // smaller than raw): that cut ships normally and the plant waits.
    let planted_dev = f
        .older_dev
        .as_ref()
        .filter(|o| crate::PLANTS && plants.dev_delta_base && Some(*o) != f.held_dev.as_ref())
        .and_then(|older| devdelta::encode(&dev, older));
    let encoded_dev = match planted_dev {
        Some(enc) => {
            say(&format!("planted-dev-delta-base {epoch}"))?;
            Some(enc)
        }
        None => f.held_dev.as_ref().and_then(|b| devdelta::encode(&dev, b)),
    };
    let dev_kind = if encoded_dev.is_some() {
        delta::Dev::Xor
    } else {
        delta::Dev::Raw
    };
    payload.extend_from_slice(encoded_dev.as_deref().unwrap_or(&dev));
    let raw = delta::seal(
        delta::Header {
            epoch,
            parent: f.parent,
            pages: n("pages")?,
            blocks: n("blocks")?,
            frames: n("frames")?,
            blob: (payload.len() - blob_at) as u64,
            crc: 0,
            dev: dev_kind,
            dev_crc: crc32c(&dev),
            enc: delta::Encoding::Raw,
            enc_bytes: 0,
            raw_crc: 0,
        },
        &payload,
    )?;
    let shipped = delta::layout(&raw, &payload)?;
    let missed = compared.as_ref().map_or_else(Vec::new, |(_, _, changed)| {
        delta::missed(changed, &shipped.pages)
    });
    let carries_victim = f
        .victim
        .is_some_and(|v| shipped.pages.binary_search(&v).is_ok());
    // PoC-H: encoded against the shadow before it takes this batch.
    let planted_xor = match (&f.older_pages, f.shadow.as_deref()) {
        (Some(older), Some(sh)) if crate::PLANTS && !seed => shipped
            .pages
            .iter()
            .rev()
            .find(|&&p| older.get(&p).is_some_and(|o| o[..] != *page_of(sh, p)))
            .copied(),
        _ => None,
    };
    let enc_t = now_ns();
    let encoded = if f.pages == delta::Encoding::Raw {
        None
    } else {
        let zero = [0u8; delta::PAGE];
        let sh = f.shadow.as_deref();
        let older = f.older_pages.as_ref();
        let (h, p, st) = delta::encode_pages(
            &raw,
            &payload,
            f.pages,
            |p| match (sh, older) {
                (_, Some(o)) if Some(p) == planted_xor => &o[&p][..],
                (Some(sh), _) => page_of(sh, p),
                (None, _) => &zero,
            },
            sh.is_some(),
        )?;
        Some((h, p, st, (now_ns() - enc_t) / 1000))
    };
    if let Some(sh) = f.shadow.as_mut() {
        if let Some(older) = f.older_pages.as_mut() {
            older.clear();
            for &p in &shipped.pages {
                older.insert(p, page_of(sh, p).to_vec());
            }
        }
        // Sealed: the shadow takes exactly what the standby will hold.
        shipped.apply(sh)?;
    }
    if let Some(p) = planted_xor {
        f.older_pages = None;
        say(&format!(
            "planted-xor-base {:#x} epoch {epoch}",
            p * delta::PAGE as u64
        ))?;
    }
    let (header, payload, enc) = match encoded {
        Some((h, p, st, us)) => (h, p, Some((st, us))),
        None => (raw, payload, None),
    };
    if let Some(p) = reference {
        let path = p.with_extension("dev");
        std::fs::write(&path, &dev).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let r = EpochRecord {
        epoch,
        stop_t,
        stopped_t,
        blocked_t,
        migrate_t,
        completed_t,
        cont_t,
        resumed_t,
        compare_t: compared.as_ref().map(|c| c.0),
        compared_t: compared.as_ref().map(|c| c.1),
        pages: Some(header.pages),
        dirty: Some(n("dirty")?),
        save_us: Some(n("save-us")?),
        sync_us: Some(n("sync-us")?),
        copy_us: Some(n("copy-us")?),
        changed: compared.as_ref().map(|c| c.2.len() as u64),
        missed: compared.as_ref().map(|_| missed.len() as u64),
        dev_bytes: Some(dev.len() as u64),
        enc_us: enc.map(|e| e.1),
        enc_same: enc.map(|e| e.0.same),
        chg_bytes: enc
            .filter(|_| f.shadow.is_some())
            .map(|e| e.0.changed_bytes),
        cpusync_us: Some(n("cpusync-us")?),
        copy_threads: Some(n("copy-threads")?),
        entry_t: stamp("entry-t")?,
        paused_t: stamp("paused-t")?,
        notified_t: stamp("notified-t")?,
        started_t: stamp("started-t")?,
        ..EpochRecord::default()
    };
    Ok((
        r,
        ForkBatch {
            header,
            payload,
            dev,
            missed,
            carries_victim,
        },
    ))
}

/// Poll until the migration is `completed` and the VM `postmigrate`
/// (QEMU sets the run state after the status, under the BQL; a `cont` in
/// between would be overridden). Returns when `completed` was first seen
/// and that `query-migrate` reply.
fn wait_migrated(qmp: &mut Qmp, uri: &str) -> Result<(u64, String)> {
    let deadline = Instant::now() + MIGRATE_TIMEOUT;
    let (t, reply) = loop {
        let q = qmp.execute(r#"{"execute": "query-migrate"}"#)?;
        match qmp::field(&q, "status")? {
            "completed" => break (now_ns(), q),
            "failed" | "cancelled" | "cancelling" => {
                return Err(format!("migration to {uri} ended: {q}"));
            }
            _ if Instant::now() > deadline => {
                return Err(format!(
                    "migration to {uri} not completed within {MIGRATE_TIMEOUT:?}: {q}"
                ));
            }
            _ => thread::sleep(POLL),
        }
    };
    loop {
        let s = qmp.execute(r#"{"execute": "query-status"}"#)?;
        match qmp::field(&s, "status")? {
            "postmigrate" => return Ok((t, reply)),
            "paused" | "finish-migrate" if Instant::now() <= deadline => thread::sleep(POLL),
            _ => return Err(format!("after the migration to {uri}: {s}")),
        }
    }
}

/// Send the checkpoint file and wait until the standby stored it.
fn ship(
    link: &mut TcpStream,
    acks: &mut BufReader<TcpStream>,
    file: &Path,
    r: &mut EpochRecord,
) -> Result<()> {
    let mut f = File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    link.write_all(checkpoint::header(r.epoch, r.bytes).as_bytes())
        .map_err(|e| format!("ship {}: {e}", r.epoch))?;
    let sent = io::copy(&mut f, link).map_err(|e| format!("ship {}: {e}", r.epoch))?;
    if sent != r.bytes {
        return Err(format!(
            "ship {}: sent {sent} bytes, the file had {}",
            r.epoch, r.bytes
        ));
    }
    r.shipped_t = Some(now_ns());
    let mut line = String::new();
    acks.read_line(&mut line)
        .map_err(|e| format!("ack of {}: {e}", r.epoch))?;
    checkpoint::check_ack(&line, r.epoch)?;
    r.acked_t = Some(now_ns());
    Ok(())
}

/// Plant and mode combinations that make sense, checked before anything
/// happens.
/// The settings [`run`] refuses, checked without touching QEMU, the gate
/// or the network (`bennu-rig supervise --check yes`: the node agent's
/// start).
pub fn check_config(cfg: &Config) -> Result<()> {
    let delta = matches!(cfg.capture, Capture::Delta { .. });
    let fork = matches!(cfg.capture, Capture::Cut { .. });
    let checked = matches!(
        cfg.capture,
        Capture::Cut {
            cross_check: true,
            ..
        }
    );
    if cfg.inflight == 0 {
        return Err("--inflight 0: at least one batch is in flight".into());
    }
    if cfg.inflight > 1 {
        // The pipelined path covers the shipping path only; the
        // synchronous one keeps every oracle, crash point and plant.
        let fits = matches!(
            cfg.capture,
            Capture::Cut {
                cross_check: false,
                ..
            }
        ) && cfg.gate == GateKind::Queue
            && matches!(cfg.policy, Policy::Output { .. } | Policy::Periodic { .. })
            && matches!(cfg.plant(), Plant::None | Plant::ReleaseNext)
            && cfg.crash_point.is_none()
            && cfg.epochs.is_none()
            && cfg.keep_ram.is_none();
        if !fits {
            return Err(format!(
                "--inflight {} needs --capture cut, --gate queue, --policy output, output-bg or \
                 periodic, and no --epochs, --crash-point, --keep-ram or --plant other than \
                 release-next",
                cfg.inflight
            ));
        }
    }
    if let Some((period, rounds)) = cfg.preship {
        let fits = fork
            && cfg.pages == delta::Encoding::Raw
            && cfg.gate == GateKind::Queue
            && matches!(cfg.policy, Policy::Output { .. })
            && cfg.inflight == 1;
        if !fits || !(1..=3).contains(&rounds) || period.is_zero() {
            // xlz4 would need each pre-shipped page XORed against what the
            // standby holds at that moment (TASK-0098's base question).
            return Err(
                "--preship R,K needs R > 0, K 1 to 3, --capture cut or cut-checked, raw pages, \
                 --gate queue, --policy output or output-bg and --inflight 1"
                    .into(),
            );
        }
    }
    if cfg.start_sole
        && !(fork
            && cfg.gate == GateKind::Queue
            && cfg.serving.is_some()
            && cfg.reprotect.is_some()
            && cfg.inflight == 1)
    {
        return Err("--start sole needs --capture cut, --gate queue, --term (with its witness), --reprotect-ms and --inflight 1".into());
    }
    if cfg.live_seed > 0 && !fork {
        return Err("--live-seed N needs --capture cut or cut-checked".into());
    }
    if cfg.seed_base.is_some() && (cfg.live_seed == 0 || checked) {
        // The cross-check's shadow starts all zero, not as the old RAM.
        return Err("--seed-base needs --live-seed N and --capture cut".into());
    }
    match cfg.plant() {
        Plant::SkipSeedPass if cfg.live_seed == 0 => {
            Err("--plant skip-seed-pass needs --live-seed N".into())
        }
        Plant::NoRestart if !fork || cfg.live_seed > 0 || cfg.seed_base.is_some() => Err(
            "--plant no-restart needs --capture cut or cut-checked and no --live-seed".into(),
        ),
        Plant::ReleaseNext if cfg.inflight < 2 => {
            Err("--plant release-next needs --inflight 2 or more".into())
        }
        Plant::DropPage if !delta || cfg.reference.is_none() => {
            Err("--plant drop-page needs --ram, --epochs and --reference".into())
        }
        Plant::ClearDirtyBit if !checked || cfg.reference.is_none() => Err(
            "--plant clear-dirty-bit needs --capture cut-checked, --epochs and --reference".into(),
        ),
        Plant::StallMidShip if !(delta || fork) => Err("--plant stall-mid-ship needs --ram".into()),
        Plant::BlindTrigger if !matches!(cfg.policy, Policy::Output { .. }) => {
            Err("--plant blind-trigger needs --policy output".into())
        }
        Plant::ReleaseAhead if cfg.gate != GateKind::Queue => {
            Err("--plant release-ahead needs --gate queue".into())
        }
        _ if cfg.gate == GateKind::Queue && !fork => {
            Err("--gate queue needs --capture cut or cut-checked (x-bennu-cut closes its epochs)".into())
        }
        Plant::FailAfterClear if !checked || cfg.victim.is_none() || cfg.reference.is_none() => Err(
            "--plant fail-after-clear needs --capture cut-checked, --victim, --epochs and --reference"
                .into(),
        ),
        Plant::DevField if !fork || cfg.keep_dev.is_none() => {
            Err("--plant dev-field needs --capture cut or cut-checked and --keep-dev".into())
        }
        Plant::DevDeltaBase if !fork => {
            Err("--plant dev-delta-base needs --capture cut or cut-checked".into())
        }
        Plant::DropVq if !fork => Err("--plant drop-vq needs --capture cut or cut-checked".into()),
        Plant::LateHold if cfg.gate != GateKind::Queue => {
            Err("--plant late-hold needs --gate queue".into())
        }
        Plant::ReleaseOnSend if !fork || cfg.inflight > 1 => Err(
            "--plant release-on-send needs --capture cut or cut-checked and one batch in flight"
                .into(),
        ),
        Plant::XorBase if !fork || cfg.pages != delta::Encoding::Xlz4 => {
            Err("--plant xor-base needs --capture cut or cut-checked and --pages xlz4".into())
        }
        _ if cfg.pages != delta::Encoding::Raw && !fork => {
            Err("--pages zlz4|xlz4 needs --capture cut or cut-checked".into())
        }
        Plant::FailFused
            if !fork || checked || !cfg.fuse || cfg.gate != GateKind::Queue || cfg.keep_ram.is_some() =>
        {
            Err("--plant fail-fused needs fused cuts: --capture cut, --gate queue, no --fuse no, no --keep-ram".into())
        }
        _ if (cfg.crash_point.is_some() || cfg.keep_ram.is_some()) && !fork => {
            Err("--crash-point and --keep-ram need --capture cut or cut-checked".into())
        }
        _ if cfg.crash_point.is_some() && cfg.plant().stdin_word().is_some() => Err(
            "--crash-point is armed through stdin, as is this --plant: give one of them".into(),
        ),
        _ if cfg
            .crash_point
            .is_some_and(|p| p.side() != crashpoint::Side::Supervisor) =>
        {
            Err("--crash-point: that point is the receiver's".into())
        }
        _ if cfg.keep_dev.is_some() && !(delta || fork) => {
            Err("--keep-dev needs --ram (full checkpoints carry all of RAM)".into())
        }
        _ if cfg.victim.is_some() && !checked => Err("--victim needs --capture cut-checked".into()),
        _ if cfg.reference.is_some() && (!(delta || fork) || cfg.epochs.is_none()) => {
            Err("--reference needs --ram and --epochs".into())
        }
        _ => Ok(()),
    }
}

/// Delta mode: send the batch of `pages` (read from the shadow, which holds
/// their values at the cut) and the device state `blob`, and wait until
/// the standby applied it. The shipped batch becomes the parent.
fn ship_delta(
    link: &mut TcpStream,
    acks: &mut BufReader<TcpStream>,
    blob: &[u8],
    d: &mut Delta,
    pages: &[u64],
    r: &mut EpochRecord,
    stall: bool,
) -> Ended<()> {
    let (h, payload) = delta::encode(r.epoch, d.parent, pages, &d.shadow, blob);
    r.bytes = (h.line().len() + payload.len()) as u64;
    r.encoded_t = Some(now_ns());
    send_batch(link, acks, &h, &payload, r, stall, None, None)?;
    d.parent = r.epoch;
    Ok(())
}

/// What a batch's wait for its ack ended in.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shipped {
    Acked,
    /// The standby was given up: the witness granted this primary the
    /// next term ([`Late`]).
    Sole,
    /// The stream failed (closed, reset, a failed write): the standby is
    /// gone whatever the reason, so this batch will never be acked. Only
    /// a bounded wait reports it; the caller takes the sole path.
    Lost(String),
}

/// The bound on a batch's wait for its ack (`--unprotected-after`), and
/// what to do each time it passes: `ask` gets the time waited and says
/// whether the witness granted this primary the next term (it serves on
/// unprotected, PRD decision 15); if not, it waits another bound.
struct Late<'a> {
    bound: Duration,
    ask: &'a mut dyn FnMut(Duration) -> Ended<bool>,
}

/// Send one batch and wait until the standby committed it. `stall`, or
/// `hold` at [`CrashPoint::MidTransfer`]: send half of it, say `stalled`
/// (or `held`), and hang until killed. `late`: from when the batch is
/// handed to the socket, the send and the wait for the ack are bounded
/// as [`Late`] says; without it they wait as long as it takes.
#[allow(clippy::too_many_arguments)]
fn send_batch(
    link: &mut TcpStream,
    acks: &mut BufReader<TcpStream>,
    h: &delta::Header,
    payload: &[u8],
    r: &mut EpochRecord,
    stall: bool,
    hold: Option<CrashPoint>,
    late: Option<Late>,
) -> Ended<Shipped> {
    if let Some(late) = late {
        return send_batch_bounded(link, acks, h, payload, r, late);
    }
    let line = h.line();
    let mid_transfer = hold == Some(CrashPoint::MidTransfer);
    if stall || mid_transfer {
        let half = &payload[..payload.len() / 2];
        link.write_all(line.as_bytes())
            .and_then(|()| link.write_all(half))
            .and_then(|()| link.flush())
            .map_err(|e| format!("ship batch {} (stalling): {e}", r.epoch))?;
        if mid_transfer {
            hold_at(CrashPoint::MidTransfer, r.epoch, h.parent)?;
        }
        say(&format!(
            "stalled {} {} of {}",
            r.epoch,
            half.len(),
            payload.len()
        ))?;
        loop {
            thread::park();
        }
    }
    link.write_all(line.as_bytes())
        .and_then(|()| link.write_all(payload))
        .map_err(|e| format!("ship batch {}: {e}", r.epoch))?;
    r.shipped_t = Some(now_ns());
    let mut ack = String::new();
    acks.read_line(&mut ack)
        .map_err(|e| format!("ack of batch {}: {e}", r.epoch))?;
    delta::check_ack(&ack, r.epoch)?;
    r.acked_t = Some(now_ns());
    Ok(Shipped::Acked)
}

/// [`send_batch`] with the send and the ack bounded by `late`: the
/// socket's timeouts are set to what is left until the next deadline, and
/// at each deadline the witness is asked. A partial write or ack line is
/// kept and continued. The timeouts are cleared again before returning,
/// except after a stream error ([`Shipped::Lost`]): that stream is done.
fn send_batch_bounded(
    link: &mut TcpStream,
    acks: &mut BufReader<TcpStream>,
    h: &delta::Header,
    payload: &[u8],
    r: &mut EpochRecord,
    late: Late,
) -> Ended<Shipped> {
    use std::io::{ErrorKind, Read as _};
    let Late { bound, ask } = late;
    let start = Instant::now();
    let mut deadline = start + bound;
    let timed_out = |e: &io::Error| matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut);
    // Set the socket's timeouts to what is left until `deadline`; at the
    // deadline, ask; Ok(true): the witness granted, give up the batch.
    let mut wait = |link: &TcpStream, deadline: &mut Instant| -> Ended<bool> {
        let now = Instant::now();
        if now >= *deadline {
            if ask(now - start)? {
                return Ok(true);
            }
            *deadline = Instant::now() + bound;
        }
        let left = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        link.set_write_timeout(Some(left))
            .and_then(|()| link.set_read_timeout(Some(left)))
            .map_err(|e| format!("replication socket timeouts: {e}"))?;
        Ok(false)
    };
    let line = h.line();
    let parts = [line.as_bytes(), payload];
    let mut ack = Vec::new();
    let gave_up = 'ship: {
        for part in parts {
            let mut off = 0;
            while off < part.len() {
                if wait(link, &mut deadline)? {
                    break 'ship true;
                }
                match link.write(&part[off..]) {
                    Ok(0) => {
                        return Ok(Shipped::Lost(format!(
                            "ship batch {}: connection closed",
                            r.epoch
                        )));
                    }
                    Ok(n) => off += n,
                    Err(e) if timed_out(&e) || e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => return Ok(Shipped::Lost(format!("ship batch {}: {e}", r.epoch))),
                }
            }
        }
        r.shipped_t = Some(now_ns());
        loop {
            if wait(link, &mut deadline)? {
                break 'ship true;
            }
            let mut byte = [0u8; 64];
            match acks.read(&mut byte) {
                Ok(0) => {
                    return Ok(Shipped::Lost(format!(
                        "ack of batch {}: connection closed",
                        r.epoch
                    )));
                }
                Ok(n) => {
                    ack.extend_from_slice(&byte[..n]);
                    if ack.ends_with(b"\n") {
                        break 'ship false;
                    }
                }
                Err(e) if timed_out(&e) || e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Ok(Shipped::Lost(format!("ack of batch {}: {e}", r.epoch))),
            }
        }
    };
    if gave_up {
        return Ok(Shipped::Sole);
    }
    link.set_write_timeout(None)
        .and_then(|()| link.set_read_timeout(None))
        .map_err(|e| format!("replication socket timeouts: {e}"))?;
    delta::check_ack(&String::from_utf8_lossy(&ack), r.epoch)?;
    r.acked_t = Some(now_ns());
    Ok(Shipped::Acked)
}

fn file_len(p: &Path) -> Result<u64> {
    Ok(std::fs::metadata(p)
        .map_err(|e| format!("{}: {e}", p.display()))?
        .len())
}

fn connect_qmp(vm_dir: &Path) -> Result<Qmp> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match Qmp::connect(
            vm_dir,
            qmp::SUPERVISOR_SOCKET,
            &vm_dir.join("supervisor-qmp.log"),
            "supervisor QMP",
        ) {
            Ok(q) => return Ok(q),
            Err(e) if Instant::now() > deadline => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// What the scheduler says about one thread: cumulative run-queue wait (ns,
/// `schedstat`) and major page faults (`stat`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct ThreadStat {
    wait_ns: u64,
    majflt: u64,
}

/// [`ThreadStat`] of the task directory `/proc/<pid>/task/<tid>`; None if
/// the kernel lacks either file.
fn thread_stat(task: &Path) -> Option<ThreadStat> {
    let read = |f: &str| std::fs::read_to_string(task.join(f)).ok();
    Some(ThreadStat {
        wait_ns: crate::policy::parse_schedstat_wait(&read("schedstat")?)?,
        majflt: crate::policy::parse_stat_majflt(&read("stat")?)?,
    })
}

/// What a thread did between two samples, for a gap log line: time spent
/// runnable but waiting for a CPU, and major faults (blocked on a page
/// read). A gap with neither slept or blocked elsewhere. Pure.
fn describe_gap(from: Option<ThreadStat>, to: Option<ThreadStat>) -> String {
    match (from, to) {
        (Some(a), Some(b)) => format!(
            "run-queue-wait-us {} major-faults {}",
            b.wait_ns.saturating_sub(a.wait_ns) / 1000,
            b.majflt.saturating_sub(a.majflt)
        ),
        _ => "run-queue-wait-us unknown major-faults unknown".to_string(),
    }
}

/// The heartbeat thread's last send, read when the supervisor returns: a
/// stall that ends in the process's exit is never followed by a late send,
/// so without this it would go unlogged.
#[derive(Default)]
struct HeartbeatLast {
    /// Sequence number, send time (ns) and the thread's stat at that send.
    sent: Mutex<Option<(u64, u64, Option<ThreadStat>)>>,
    task: OnceLock<PathBuf>,
}

/// Logs the heartbeat thread's silence since its last send when dropped,
/// i.e. when [`run`] returns.
struct HeartbeatGuard(&'static str, Arc<HeartbeatLast>);

impl Drop for HeartbeatGuard {
    fn drop(&mut self) {
        let sent = *self.1.sent.lock().unwrap_or_else(|e| e.into_inner());
        let Some((seq, t, at)) = sent else { return };
        let now = self.1.task.get().and_then(|p| thread_stat(p));
        eprintln!(
            "bennu-rig supervise: {} {seq} last-sent silent-us {} {} at-exit",
            self.0,
            now_ns().saturating_sub(t) / 1000,
            describe_gap(at, now)
        );
    }
}

/// Heartbeat to the standby's detector (`detect.rs`): one UDP datagram
/// every `period`, from its own thread and socket, so it never queues
/// behind a batch on the replication stream. It ends with the process.
/// Each heartbeat carries how long QEMU has been stalled on a liveness
/// query ([`start_liveness`], [`crate::detect::Stall`]), so a QEMU that
/// hangs while the supervisor lives is seen by the standby
/// (`detect::QEMU_STALL`).
///
/// `BENNU_PIN_HEARTBEAT=<cpu>` pins this thread alone to that CPU (a rig
/// experiment: a sender on a core of its own). A send more than three
/// periods after the previous one is logged with what the thread did in
/// between ([`describe_gap`]); the returned guard logs the silence since
/// the last send when [`run`] returns.
///
/// Once a monitor of this process saw QEMU close it, each heartbeat says
/// QEMU is gone ([`crate::detect::QEMU_GONE`], TASK-0133), so the standby
/// and the witness need not wait out a silence; `fake_gone` (the
/// `false-qemu-gone` plant, armed) says so while QEMU runs.
///
/// While `stepped_down` is set (the client uplink is down, `uplink.rs`)
/// each heartbeat says so ([`crate::detect::UPLINK_GONE`], TASK-0183):
/// the standby and the witness take it as a gone QEMU, at once, instead
/// of waiting out a silence. A gone QEMU wins: it does not come back.
fn start_heartbeat(
    name: &'static str,
    to: SocketAddr,
    period: Duration,
    live: Arc<Liveness>,
    fake_gone: Option<Arc<AtomicBool>>,
    stepped_down: Option<Arc<AtomicBool>>,
) -> Result<HeartbeatGuard> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("{name} socket: {e}"))?;
    let pin = match std::env::var("BENNU_PIN_HEARTBEAT") {
        Ok(v) if !v.is_empty() => Some(
            v.parse::<usize>()
                .map_err(|e| format!("BENNU_PIN_HEARTBEAT '{v}': {e}"))?,
        ),
        _ => None,
    };
    let rt = crate::rtprio::from_env()?;
    let last = Arc::new(HeartbeatLast::default());
    let shared = Arc::clone(&last);
    crate::rtprio::spawn(name, rt, move || {
        // "/proc/thread-self" links to "<pid>/task/<tid>".
        let task = std::fs::read_link("/proc/thread-self")
            .map(|p| Path::new("/proc").join(p))
            .unwrap_or_else(|_| PathBuf::from("/proc/thread-self"));
        let _ = shared.task.set(task.clone());
        if let Some(cpu) = pin {
            match pin_thread(cpu) {
                Ok(()) => eprintln!("bennu-rig supervise: {name} thread pinned to CPU {cpu}"),
                Err(e) => eprintln!("bennu-rig supervise: {name} pin to CPU {cpu}: {e}"),
            }
        }
        let start = Instant::now();
        let mut seq = 0u64;
        let mut prev = now_ns();
        let mut prev_stat = thread_stat(&task);
        let mut stall = crate::detect::Stall::default();
        loop {
            seq += 1;
            let t = now_ns();
            let outstanding = live.pending.load(Ordering::SeqCst) != 0;
            let gone = crate::qmp::closed_seen()
                || fake_gone.as_ref().is_some_and(|f| f.load(Ordering::SeqCst));
            let down = stepped_down
                .as_ref()
                .is_some_and(|s| s.load(Ordering::SeqCst));
            let qemu_stall_us = if gone {
                crate::detect::QEMU_GONE
            } else if down {
                crate::detect::UPLINK_GONE
            } else {
                stall.step(t, outstanding, live.sample())
            };
            let beat = crate::detect::render(seq, t, qemu_stall_us, PHASE.get());
            if let Err(e) = sock.send_to(beat.as_bytes(), to) {
                eprintln!("bennu-rig supervise: {name} {seq} to {to}: {e}");
            }
            // Stamped before the send: a send that blocks delays this
            // heartbeat without showing in its gap, only in the next one.
            let send = Duration::from_nanos(now_ns().saturating_sub(t));
            if send > period {
                eprintln!(
                    "bennu-rig supervise: {name} {seq} send-us {}",
                    send.as_micros()
                );
            }
            let stat = thread_stat(&task);
            let gap = Duration::from_nanos(t.saturating_sub(prev));
            if gap > period * 3 {
                eprintln!(
                    "bennu-rig supervise: {name} {seq} sent-gap-us {} {}",
                    gap.as_micros(),
                    describe_gap(prev_stat, stat)
                );
            }
            prev = t;
            prev_stat = stat;
            *shared.sent.lock().unwrap_or_else(|e| e.into_inner()) = Some((seq, t, stat));
            let due = start + period * u32::try_from(seq).unwrap_or(u32::MAX);
            thread::sleep(due.saturating_duration_since(Instant::now()));
        }
    })?;
    if let Some(p) = rt {
        eprintln!("bennu-rig supervise: {name} thread SCHED_FIFO {p}");
    }
    Ok(HeartbeatGuard(name, last))
}

/// What the heartbeat thread reads to report QEMU's stall
/// ([`crate::detect::Stall`]): when the outstanding liveness query was
/// sent (ns, 0 while none is), and the schedstat files of QEMU's main
/// thread, its vCPU threads and the liveness thread.
struct Liveness {
    pending: Arc<AtomicU64>,
    qemu_main: PathBuf,
    vcpus: Vec<PathBuf>,
    thread: Arc<OnceLock<PathBuf>>,
}

impl Liveness {
    /// The counters now; a file that cannot be read (its thread gone)
    /// reads as 0, which never counts as progress.
    fn sample(&self) -> crate::detect::Progress {
        let read = |p: &Path, parse: fn(&str) -> Option<u64>| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|t| parse(&t))
                .unwrap_or(0)
        };
        let wait = crate::policy::parse_schedstat_wait;
        crate::detect::Progress {
            qemu_busy_ns: read(&self.qemu_main, crate::policy::parse_schedstat_busy),
            // Any vCPU waiting for a CPU is QEMU not getting one.
            vcpu_wait_ns: self.vcpus.iter().map(|p| read(p, wait)).sum(),
            liveness_wait_ns: self
                .thread
                .get()
                .map_or(0, |t| read(&t.join("schedstat"), wait)),
        }
    }
}

/// Ask QEMU `query-status` on its liveness monitor every `period`, from a
/// thread of its own; first find QEMU's main and vCPU threads
/// (`query-cpus-fast`, the vCPUs' thread group). On an error (QEMU gone,
/// or no reply within the QMP timeout) the thread logs it and ends with
/// the query left outstanding.
fn start_liveness(vm_dir: &Path, period: Duration) -> Result<Liveness> {
    let mut q = Qmp::connect(
        vm_dir,
        qmp::LIVENESS_SOCKET,
        Path::new("/dev/null"),
        "QEMU liveness",
    )?;
    let vcpus = vcpu_threads(&q.execute(r#"{"execute": "query-cpus-fast"}"#)?)?;
    let status = format!("/proc/{}/status", vcpus[0]);
    let pid = std::fs::read_to_string(&status)
        .ok()
        .and_then(|t| crate::policy::parse_status_tgid(&t))
        .ok_or_else(|| format!("{status}: no Tgid"))?;
    let task = |tid: u64| PathBuf::from(format!("/proc/{pid}/task/{tid}/schedstat"));
    let live = Liveness {
        pending: Arc::new(AtomicU64::new(0)),
        qemu_main: task(pid),
        vcpus: vcpus.into_iter().map(task).collect(),
        thread: Arc::new(OnceLock::new()),
    };
    let (sent, me) = (Arc::clone(&live.pending), Arc::clone(&live.thread));
    thread::spawn(move || {
        if let Ok(p) = std::fs::read_link("/proc/thread-self") {
            let _ = me.set(Path::new("/proc").join(p));
        }
        let e = ask_liveness(&mut q, &sent, period);
        eprintln!("bennu-rig supervise: liveness query: {e}");
    });
    Ok(live)
}

/// Retry a failed `x-bennu-cut` (error `first`) once with `cmd`, unfused,
/// in the same stopped window. Returns the reply and whether the caller
/// then sends `cont`: not when the fused cut was refused because the VM
/// was not running, since then someone else stopped it (an operator, a
/// guest panic, an I/O-error pause) and it stays stopped.
fn retry_cut(
    qmp: &mut Qmp,
    epoch: u64,
    fused: bool,
    cut: &dyn Fn(&str) -> String,
    first: &str,
) -> Result<(String, After)> {
    eprintln!("bennu-rig supervise: epoch {epoch}: x-bennu-cut failed, retrying once: {first}");
    let after = if fused {
        let st = qmp.execute(r#"{"execute": "query-status"}"#)?;
        if qmp::field(&st, "running")? == "true" {
            After::Resumed
        } else {
            eprintln!(
                "bennu-rig supervise: epoch {epoch}: the VM was stopped by someone else ({}); cut, not resumed",
                qmp::field(&st, "status").unwrap_or_default()
            );
            After::Stopped
        }
    } else {
        After::Cont
    };
    let extra = if after == After::Resumed {
        r#", "resume": true"#
    } else {
        ""
    };
    let r = qmp
        .execute_unbounded(&cut(extra))
        .map_err(|e2| format!("epoch {epoch}: x-bennu-cut failed twice: {first}; then {e2}"))?;
    Ok((r, after))
}

/// How [`retry_cut`] leaves the VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// Retried fused: the cut resumed it.
    Resumed,
    /// Stopped by this supervisor's `stop`: the caller sends `cont`.
    Cont,
    /// Stopped by something else: left stopped.
    Stopped,
}

/// Ask `query-status` every `period`; `sent` holds the stamp of the
/// question while it is unanswered, else 0. Returns the monitor's error.
fn ask_liveness(q: &mut Qmp, sent: &AtomicU64, period: Duration) -> String {
    loop {
        sent.store(now_ns(), Ordering::SeqCst);
        if let Err(e) = q.execute_unbounded(r#"{"execute": "query-status"}"#) {
            return e;
        }
        sent.store(0, Ordering::SeqCst);
        thread::sleep(period);
    }
}

unsafe extern "C" {
    fn sched_setaffinity(pid: i32, cpusetsize: usize, mask: *const u64) -> i32;
}

/// Pin the calling thread to `cpu`.
fn pin_thread(cpu: usize) -> Result<()> {
    let mut mask = [0u64; 16];
    let word = mask
        .get_mut(cpu / 64)
        .ok_or_else(|| format!("CPU {cpu} beyond {} CPUs", 16 * 64))?;
    *word = 1 << (cpu % 64);
    // SAFETY: pid 0 is the calling thread; the mask outlives the call and
    // its size is passed exactly.
    let r = unsafe { sched_setaffinity(0, std::mem::size_of_val(&mask), mask.as_ptr()) };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    }
}

/// A seed batch (parent 0) without a live seed carries all of RAM: its
/// wait for the ack may take `--unprotected-after` plus its size at this
/// floor rate before the primary goes sole, so a large stopped seed does
/// not end every re-protection in another sole claim.
const SEED_FLOOR_BYTES_PER_S: u64 = 100_000_000;

/// The extra wait [`SEED_FLOOR_BYTES_PER_S`] allows `bytes` of seed.
fn seed_allowance(bytes: usize) -> Duration {
    Duration::from_millis(bytes as u64 * 1000 / SEED_FLOOR_BYTES_PER_S)
}

/// Exit status of a supervisor that ended [`End::LostLease`]: another node
/// holds a later term, so this one must not serve; a node agent comes back
/// as a standby.
pub const LOST_LEASE_EXIT: u8 = 4;

/// A supervisor serves only as the witness's holder of its term: a
/// node started from a static config after another node took over
/// (a power-cycled old primary) must not protect, let alone release,
/// anything. A lease naming another node, or another term, ends it with
/// [`End::LostLease`] before it touches QEMU; a witness that cannot be asked
/// within [`CONNECT_TIMEOUT`] is an error.
fn holds_lease(s: &Serving) -> Ended<()> {
    let l = crate::witness::lease_within(s.witness, CONNECT_TIMEOUT)?;
    if l.term == s.term && l.holder == s.node {
        return Ok(());
    }
    Err(End::LostLease(format!(
        "serving as {} under term {}, but the witness's lease is term {} held by {}",
        s.node, s.term, l.term, l.holder
    )))
}

pub use crate::timers::{REPROTECT_RETRY, UNPROTECTED_AFTER};

/// The batch of `epoch` has waited `waited` for its ack: ask the witness
/// for the term after the one this primary serves under. The granted
/// term, logged `unprotected`; `None` if the witness refused for another
/// reason than a lost lease, or could not be asked (logged
/// `sole-refused` / `sole-failed`: the primary keeps holding and asks
/// again a bound later). A stale-term refusal means the standby was
/// granted the term (this primary is fenced): an error, the supervisor
/// ends holding.
fn ask_sole(
    s: &Serving,
    epoch: u64,
    waited: Duration,
    plant: Plant,
    log: &mut Sink,
) -> Ended<Option<u64>> {
    let ms = waited.as_millis();
    if plant == Plant::OpenWithoutGrant {
        let t = s.term + 1;
        let line = format!("planted-open-without-grant {t} epoch {epoch} unacked-ms {ms}");
        say(&line)?;
        log.write_all(format!("{} {line}\n", now_ns()).as_bytes())
            .and_then(|()| log.flush())
            .map_err(|e| format!("supervisor log: {e}"))?;
        return Ok(Some(t));
    }
    let r = crate::witness::claim(s.witness, s.term, &s.node, None, crate::timers::SOLE_CLAIM);
    let (line, out) = match r {
        Ok(crate::witness::Reply::Granted(t)) if t == s.term + 1 => (
            format!("unprotected term {t} epoch {epoch} unacked-ms {ms}"),
            Ok(Some(t)),
        ),
        Ok(crate::witness::Reply::Granted(t)) => (
            format!("sole-granted-wrong-term {t} epoch {epoch}"),
            Err(End::Fatal(format!(
                "asked for term {} after {}, granted {t}",
                s.term + 1,
                s.term
            ))),
        ),
        Ok(crate::witness::Reply::Refused(why)) if why.stale_lease.is_some() => (
            format!("sole-refused epoch {epoch} unacked-ms {ms} {why}"),
            Err(End::LostLease(format!("term {}: {why}", s.term))),
        ),
        Ok(crate::witness::Reply::Refused(why)) => (
            format!("sole-refused epoch {epoch} unacked-ms {ms} {why}"),
            Ok(None),
        ),
        Err(e) => (
            format!("sole-failed epoch {epoch} unacked-ms {ms} {e}"),
            Ok(None),
        ),
    };
    eprintln!("bennu-rig supervise: {line}");
    log.write_all(format!("{} {line}\n", now_ns()).as_bytes())
        .and_then(|()| log.flush())
        .map_err(|e| format!("supervisor log: {e}"))?;
    out
}

/// The witness named this primary sole holder of `term`: open the gate
/// (everything held leaves, later output passes), close the replication
/// stream, write the status file and say `unprotected <term>`. The
/// heartbeats go on, so the witness keeps hearing the holder; the caller
/// waits for a new standby ([`wait_for_standby`]) or serves on
/// unprotected for good.
fn serve_unprotected(
    gate: &mut Gate,
    link: &TcpStream,
    cfg: &Config,
    term: u64,
    degraded: Option<&str>,
) -> Result<()> {
    gate.open(cfg.plant() == Plant::SameEpochSwitch)?;
    let _ = link.shutdown(std::net::Shutdown::Both);
    enter(cfg, Some(term), Phase::Unprotected)?;
    if let Some(why) = degraded {
        write_status(cfg, term, Phase::Unprotected, Some(why))?;
    }
    say(&format!("unprotected {term}"))
}

/// TASK-0158: an ack carries no proof that this primary still holds the
/// lease. One that waited longer than the witness's holder timeout may
/// have crossed a failover: the witness can have stopped hearing this
/// primary, fenced it and granted the standby, and a fence lifted later
/// would let the release out beside the promoted standby (two emitters,
/// H-f99f0c4f). So before such a release the lease is read: this node
/// and this term, release (`lease-checked`); anything else ends the
/// supervisor as [`End::LostLease`], holding; a witness that cannot be asked
/// keeps the output held, asking again every `--unprotected-after`
/// (`lease-failed`). `waited` runs from the batch's encoding to the
/// release. A faster release goes unchecked: a grant to another node
/// comes after the fence, and a fence is not lifted that soon (what
/// a fence lifted within the holder timeout would let out is not
/// covered). Cut capture with one batch in flight only: pipelining
/// (`--inflight`) and the PoC-A2 delta path release unchecked.
fn still_holder(
    s: &Serving,
    epoch: u64,
    waited: Duration,
    cfg: &Config,
    log: &mut Sink,
) -> Ended<()> {
    if waited <= crate::witness::HOLDER_TIMEOUT {
        return Ok(());
    }
    let ms = waited.as_millis();
    loop {
        let (line, out) = match crate::witness::lease(s.witness, crate::timers::SOLE_CLAIM) {
            Ok(l) if l.term == s.term && l.holder == s.node => (
                format!("lease-checked epoch {epoch} acked-ms {ms}"),
                Some(Ok(())),
            ),
            Ok(l) => (
                format!(
                    "lease-lost epoch {epoch} acked-ms {ms} term {} holder {}",
                    l.term, l.holder
                ),
                Some(Err(End::LostLease(format!(
                    "the ack of epoch {epoch} came after {ms} ms; serving as {} under \
                     term {}, but the witness's lease is term {} held by {}",
                    s.node, s.term, l.term, l.holder
                )))),
            ),
            Err(e) => (
                format!("lease-failed epoch {epoch} acked-ms {ms} {e}"),
                None,
            ),
        };
        log.write_all(format!("{} {line}\n", now_ns()).as_bytes())
            .and_then(|()| log.flush())
            .map_err(|e| format!("supervisor log: {e}"))?;
        match out {
            Some(r) => return r,
            None => {
                eprintln!("bennu-rig supervise: {line}");
                thread::sleep(cfg.unprotected_after.unwrap_or(UNPROTECTED_AFTER));
            }
        }
    }
}

/// TASK-0157: the replication stream failed (`why`), in the seed or with
/// the batch of `epoch` in flight: the standby is gone, whatever ended it
/// (a receiver that crashed or restarted closes or resets the stream with
/// every link up). Logged `standby-lost`; then hold, asking the witness
/// for the next term at once and every `--unprotected-after` after, until
/// it grants (the sole path of PRD decision 15). Returns the granted term.
/// A stale-term refusal (the standby won) ends the supervisor, as in
/// [`ask_sole`]. Planted `exit-on-stream-error`: ends holding instead.
fn standby_lost(s: &Serving, why: &str, epoch: u64, cfg: &Config, log: &mut Sink) -> Ended<u64> {
    let line = format!("standby-lost epoch {epoch}: {why}");
    eprintln!("bennu-rig supervise: {line}");
    log.write_all(format!("{} {line}\n", now_ns()).as_bytes())
        .and_then(|()| log.flush())
        .map_err(|e| format!("supervisor log: {e}"))?;
    if cfg.plant() == Plant::ExitOnStreamError {
        say("planted-exit-on-stream-error")?;
        return Err(why.into());
    }
    claim_sole(s, epoch, cfg, log)
}

/// TASK-0169: a self-check failed (`why`, the stall watchdog) while the
/// primary serves under a witness: its protection cannot be trusted, so it
/// degrades instead of ending with the gate holding. Logged
/// `self-check-failed`; then the sole path as for a lost standby
/// ([`claim_sole`]); the status file says `degraded`.
fn self_check_failed(
    s: &Serving,
    why: &str,
    epoch: u64,
    cfg: &Config,
    log: &mut Sink,
) -> Ended<u64> {
    let line = format!("self-check-failed epoch {epoch}: {why}");
    eprintln!("bennu-rig supervise: {line}");
    log.write_all(format!("{} {line}\n", now_ns()).as_bytes())
        .and_then(|()| log.flush())
        .map_err(|e| format!("supervisor log: {e}"))?;
    claim_sole(s, epoch, cfg, log)
}

/// Hold, asking the witness for the next term at once and every
/// `--unprotected-after` after, until it grants; the granted term. A
/// stale-term refusal ends the supervisor ([`ask_sole`]).
fn claim_sole(s: &Serving, epoch: u64, cfg: &Config, log: &mut Sink) -> Ended<u64> {
    let bound = cfg
        .unprotected_after
        .ok_or("the sole path without --unprotected-after")?;
    let since = Instant::now();
    loop {
        if let Some(term) = ask_sole(s, epoch, since.elapsed(), cfg.plant(), log)? {
            return Ok(term);
        }
        thread::sleep(bound);
    }
}

/// The witness named this primary sole holder of `term`: serve on
/// unprotected ([`serve_unprotected`]) and, with `--reprotect-ms` and the
/// queue, wait for the next standby under `term`; its stream and reader.
/// Keeps the waterlevel's view (`unacked`, `link_fd`) in step. Without
/// re-protection it never returns: it serves on unprotected for good
/// (the heartbeats go on).
#[allow(clippy::too_many_arguments)]
fn go_sole(
    gate: &mut Gate,
    link: &TcpStream,
    cfg: &Config,
    serving: &mut Option<Serving>,
    term: u64,
    (unacked, link_fd): (&AtomicU64, &AtomicI32),
    degraded: Option<&str>,
    log: &mut Sink,
) -> Result<(TcpStream, BufReader<TcpStream>)> {
    unacked.store(0, Ordering::SeqCst);
    link_fd.store(-1, Ordering::SeqCst);
    serve_unprotected(gate, link, cfg, term, degraded)?;
    // sch_plug gates hold one session: a queue only.
    let Some(retry) = cfg.reprotect.filter(|_| gate.is_queue()) else {
        loop {
            thread::park();
        }
    };
    let s = serving.as_mut().ok_or("sole without a lease")?;
    s.term = term;
    let hello_term = if cfg.plant() == Plant::StaleHello {
        say(&format!("planted-stale-hello {}", term - 1))?;
        term - 1
    } else {
        term
    };
    let (l, a) = wait_for_standby(cfg.standby, hello_term, retry, log)?;
    link_fd.store(std::os::fd::AsRawFd::as_raw_fd(&l), Ordering::SeqCst);
    Ok((l, a))
}

use crate::timers::{REPROTECT_CONNECT, REPROTECT_HELLO};

/// TASK-0138: while unprotected, try the standby's address every `retry`
/// until a receiver there answers the hello of `term` (a node that came
/// up as standby learns the term from the witness's lease). Logs
/// `standby-connected` and each refusal (`reprotect-refused <why>`: a
/// stale receiver, a refused term); a closed port or a dead address is
/// not logged. Returns the stream and its reader for the next session.
fn wait_for_standby(
    addr: SocketAddr,
    term: u64,
    retry: Duration,
    log: &mut Sink,
) -> Result<(TcpStream, BufReader<TcpStream>)> {
    loop {
        thread::sleep(retry);
        let Ok(mut s) = TcpStream::connect_timeout(&addr, REPROTECT_CONNECT) else {
            continue;
        };
        s.set_nodelay(true).map_err(|e| e.to_string())?;
        crate::tcpopt::tune_replication(std::os::fd::AsRawFd::as_raw_fd(&s))?;
        let mut acks = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
        let line = match hello_within(&mut s, &mut acks, term, REPROTECT_HELLO) {
            Ok(()) => {
                writeln!(log, "{} standby-connected {addr} term {term}", now_ns())
                    .map_err(|e| format!("supervisor log: {e}"))?;
                return Ok((s, acks));
            }
            Err(e) => format!("{} reprotect-refused {e}", now_ns()),
        };
        eprintln!("bennu-rig supervise: {line}");
        writeln!(log, "{line}").map_err(|e| format!("supervisor log: {e}"))?;
    }
}

/// This process's phase: [`enter`] is its one writer, the heartbeat
/// threads carry it. One supervisor per process.
static PHASE: phase::Shared = phase::Shared::new(Phase::Seeding);

type Acked = (Option<(u64, u64)>, Option<Instant>);

/// The newest acked epoch and its stamp, for the status file (`acked`),
/// and when the status file last said it.
static ACKED: Mutex<Acked> = Mutex::new((None, None));
/// Acks rewrite the status file at most this often (phase changes always).
const STATUS_EVERY: Duration = Duration::from_secs(1);

/// Epoch `epoch` was acked at `t`: the status file says so, at most once
/// per [`STATUS_EVERY`] (serving under `term` only: a status file names one).
fn note_acked(cfg: &Config, term: Option<u64>, epoch: u64, t: u64) -> Result<()> {
    let due = {
        let mut a = ACKED
            .lock()
            .map_err(|_| "status: lock poisoned".to_string())?;
        a.0 = Some((epoch, t));
        let due = a.1.is_none_or(|w| w.elapsed() >= STATUS_EVERY);
        if due {
            a.1 = Some(Instant::now());
        }
        due
    };
    match term {
        Some(term) if due => write_status(cfg, term, PHASE.get(), None),
        _ => Ok(()),
    }
}

/// Enter phase `p`: the heartbeats carry it from now on and, serving under
/// `term`, the status file says it ([`write_status`]).
fn enter(cfg: &Config, term: Option<u64>, p: Phase) -> Result<()> {
    PHASE.set(p);
    match term {
        Some(t) => write_status(cfg, t, p, None),
        None => Ok(()),
    }
}

/// The status file beside `supervisor.log` (`status`), replaced whole:
/// `role primary`, `term <T>`, `phase <P>`, `protected yes|no` (yes in
/// phase protected only) and, degraded, `degraded <why>` (TASK-0142's
/// first slice, TASK-0169). `cat` reads it.
fn write_status(cfg: &Config, term: u64, p: Phase, degraded: Option<&str>) -> Result<()> {
    let path = cfg
        .status
        .clone()
        .unwrap_or_else(|| cfg.log.with_file_name("status"));
    let yes = if p == Phase::Protected { "yes" } else { "no" };
    let mut text = format!(
        "role primary\nterm {term}\nphase {}\nprotected {yes}\n",
        p.word()
    );
    let acked = ACKED
        .lock()
        .map_err(|_| "status: lock poisoned".to_string())?
        .0;
    if let Some((e, t)) = acked {
        text.push_str(&format!("acked {e} {t}\n"));
    }
    if let Some(why) = degraded {
        text.push_str(&format!("degraded {}\n", why.replace('\n', " ")));
    }
    crate::evlog::write_status(&path, &text)
}

/// Open the replication stream with the term this primary serves under
/// (TASK-0143); anything but the same term back ends the supervisor.
fn hello(link: &mut TcpStream, acks: &mut BufReader<TcpStream>, term: u64) -> Result<()> {
    hello_within(link, acks, term, CONNECT_TIMEOUT)
}

/// [`hello`], its answer awaited at most `wait`.
fn hello_within(
    link: &mut TcpStream,
    acks: &mut BufReader<TcpStream>,
    term: u64,
    wait: Duration,
) -> Result<()> {
    link.write_all(delta::hello(term).as_bytes())
        .map_err(|e| format!("hello {term}: {e}"))?;
    link.set_read_timeout(Some(wait))
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    let read = acks
        .read_line(&mut reply)
        .map_err(|e| format!("hello {term}: no answer: {e}"));
    link.set_read_timeout(None).map_err(|e| e.to_string())?;
    read?;
    delta::check_hello_reply(&reply, term)
}

fn connect_receiver(addr: SocketAddr) -> Result<TcpStream> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match TcpStream::connect(addr) {
            Ok(s) => {
                s.set_nodelay(true).map_err(|e| e.to_string())?;
                crate::tcpopt::tune_replication(std::os::fd::AsRawFd::as_raw_fd(&s))?;
                return Ok(s);
            }
            Err(e) if Instant::now() > deadline => {
                return Err(format!("connect to the receiver at {addr}: {e}"));
            }
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Set `planted` once stdin says `word`. Anything else on stdin is
/// reported and ignored; end of input ends the watch.
fn watch_stdin(planted: Arc<AtomicBool>, word: &'static str) {
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(|l| l.ok()) {
            if line.trim() == word {
                planted.store(true, Ordering::SeqCst);
                if let Err(e) = say(&format!("armed {}", now_ns())) {
                    eprintln!("bennu-rig supervise: {e}");
                }
            } else {
                eprintln!("bennu-rig supervise: ignoring stdin line '{line}'");
            }
        }
    });
}

fn say(line: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|e| format!("stdout: {e}"))
}

/// A path as a QEMU URI value: no commas or quotes, which would end or
/// break the JSON string or the option.
fn opt_path(p: &Path) -> Result<String> {
    let s = p
        .to_str()
        .ok_or_else(|| format!("{}: not UTF-8", p.display()))?;
    if s.contains([',', '"', '\\']) {
        return Err(format!("{s}: checkpoint paths must not contain , \" or \\"));
    }
    Ok(s.to_string())
}

/// A guest address as `0x<hex>` or decimal, page aligned. Pure.
pub fn parse_gpa(s: &str) -> Result<u64> {
    let v = match s.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16),
        None => s.parse(),
    }
    .map_err(|e| format!("guest address {s}: {e}"))?;
    if !v.is_multiple_of(delta::PAGE as u64) {
        return Err(format!("guest address {s}: not page aligned"));
    }
    Ok(v)
}

/// The host thread ids of the vCPUs from a `query-cpus-fast` reply, in
/// order: each CPU's first `thread-id` (its `props` carry a topology
/// `thread-id` too). Pure.
pub(crate) fn vcpu_threads(reply: &str) -> Result<Vec<u64>> {
    let key = "\"thread-id\":";
    let segments: Vec<&str> = reply.split("\"cpu-index\":").collect();
    let ids = segments[..segments.len() - 1]
        .iter()
        .map(|seg| {
            let rest = seg
                .split_once(key)
                .map(|(_, r)| r.trim_start())
                .ok_or_else(|| format!("query-cpus-fast: a CPU without thread-id in {reply}"))?;
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits
                .parse()
                .map_err(|e| format!("query-cpus-fast: thread-id '{digits}': {e}"))
        })
        .collect::<Result<Vec<u64>>>()?;
    if ids.is_empty() {
        return Err(format!("query-cpus-fast: no vCPU in {reply}"));
    }
    Ok(ids)
}

/// The one vCPU's host thread ([`vcpu_threads`]); the idle policy reads
/// one vCPU's CPU time. Pure.
fn vcpu_thread(reply: &str) -> Result<u64> {
    match vcpu_threads(reply)?[..] {
        [t] => Ok(t),
        ref ts => Err(format!(
            "query-cpus-fast: want one vCPU, got {}: {reply}",
            ts.len()
        )),
    }
}

/// CPU time of the calling thread, ns (`/proc/thread-self/schedstat`).
fn thread_cpu_ns() -> Result<u64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat")
        .map_err(|e| format!("/proc/thread-self/schedstat: {e}"))?;
    s.split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("/proc/thread-self/schedstat: no run time in '{}'", s.trim()))
}

/// Page index `p` of a RAM image.
fn page_of(ram: &[u8], p: u64) -> &[u8] {
    let o = p as usize * delta::PAGE;
    &ram[o..o + delta::PAGE]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A query-status answered after the reply timeout (QEMU's main loop
    /// held by a long cut) must not end the liveness questions with one
    /// left pending: its stamp would then count as a QEMU stall forever.
    /// A failed fused cut leaves the VM as it found it, so `query-status`
    /// decides, whatever the error's text: a VM something else stopped (an
    /// operator's `stop`, a guest panic, an I/O-error pause) is cut as it
    /// is and left stopped; a running one is cut fused again.
    #[test]
    fn a_rejoin_seed_ships_each_page_once() {
        assert_eq!(union_sorted(&[1, 4, 9], &[2, 4, 10]), [1, 2, 4, 9, 10]);
        assert_eq!(union_sorted(&[], &[3]), [3]);
    }

    #[test]
    fn a_live_seed_ends_small_not_shrinking_or_at_the_cap() {
        let small = SEED_SMALL;
        // Pass 1 is all of RAM; pass 2 smaller: go on.
        assert_eq!(seed_end(1, 8, 40_000, None), None);
        assert_eq!(seed_end(2, 8, 3_000, Some(40_000)), None);
        // Small enough for the first cut: stop, whatever the cap.
        assert_eq!(seed_end(3, 8, small, Some(3_000)), Some("small"));
        assert_eq!(seed_end(3, 8, small + 1, Some(3_000)), None);
        // The guest dirties as fast as the link ships: stop.
        assert_eq!(seed_end(3, 8, 3_000, Some(3_000)), Some("not-shrinking"));
        assert_eq!(seed_end(3, 8, 3_100, Some(3_000)), Some("not-shrinking"));
        // The cap, as `--live-seed N` was before.
        assert_eq!(seed_end(2, 2, 3_000, Some(40_000)), Some("cap"));
        assert_eq!(seed_end(1, 1, 40_000, None), Some("cap"));
    }

    #[test]
    fn a_retried_cut_resumes_only_a_vm_it_stopped() {
        // The same unknown text for both: only the VM's state decides.
        let error =
            r#"{"error": {"class": "GenericError", "desc": "x-bennu-cut: some reworded failure"}}"#;
        let paused = r#"{"return": {"status": "paused", "running": false}}"#;
        let io = r#"{"return": {"status": "io-error", "running": false}}"#;
        let running = r#"{"return": {"status": "running", "running": true}}"#;
        let cmd = |extra: &str| {
            format!(r#"{{"execute": "x-bennu-cut", "arguments": {{"filename": "c"{extra}}}}}"#)
        };
        for (status, fused, want) in [
            (paused, true, After::Stopped),
            (io, true, After::Stopped),
            (running, true, After::Resumed),
            ("", false, After::Cont),
        ] {
            let mut script = vec![(Duration::ZERO, error)];
            if fused {
                script.push((Duration::ZERO, status));
            }
            script.push((Duration::ZERO, r#"{"return": {"pages": 1}}"#));
            let (mut q, asked) = qmp::fake(Duration::from_secs(5), script);
            let e = q.execute(&cmd(r#", "resume": true"#)).unwrap_err();
            let (_, after) = retry_cut(&mut q, 3, fused, &cmd, &e).unwrap();
            assert_eq!(after, want, "{status}");
            let retried = asked.try_iter().last().unwrap();
            assert_eq!(
                retried.contains("resume"),
                want == After::Resumed,
                "{retried}"
            );
        }
    }

    #[test]
    fn a_slow_liveness_answer_keeps_the_questions_going() {
        let (mut q, asked) = qmp::fake(
            Duration::from_millis(50),
            vec![(
                Duration::from_millis(300),
                r#"{"return": {"status": "running"}}"#,
            )],
        );
        let sent = Arc::new(AtomicU64::new(0));
        let s = Arc::clone(&sent);
        thread::spawn(move || ask_liveness(&mut q, &s, Duration::from_millis(10)));
        thread::sleep(Duration::from_millis(700));
        let n = asked.try_iter().count();
        assert!(
            n >= 3,
            "{n} question(s) asked, then the liveness thread gave up"
        );
    }

    #[test]
    fn thread_stat_fields_and_gap_line() {
        use crate::policy::{parse_schedstat_wait, parse_stat_majflt};
        assert_eq!(parse_schedstat_wait("123 4567 8\n"), Some(4567));
        assert_eq!(parse_schedstat_wait("123"), None);
        let stat = "7 (a) b) S 1 7 7 0 -1 4194560 100 0 42 0 5 6";
        assert_eq!(parse_stat_majflt(stat), Some(42));
        assert_eq!(parse_stat_majflt("7 (x) S 1"), None);
        // This kernel has both files, else every gap line says "unknown".
        assert!(thread_stat(Path::new("/proc/thread-self")).is_some());
        let a = ThreadStat {
            wait_ns: 1_000_000,
            majflt: 3,
        };
        let b = ThreadStat {
            wait_ns: 46_000_000,
            majflt: 5,
        };
        assert_eq!(
            describe_gap(Some(a), Some(b)),
            "run-queue-wait-us 45000 major-faults 2"
        );
        assert!(describe_gap(None, Some(b)).contains("unknown"));
    }

    #[test]
    fn pinning_this_thread_moves_it() {
        std::thread::spawn(|| {
            pin_thread(0).unwrap();
            let s = std::fs::read_to_string("/proc/thread-self/status").unwrap();
            assert!(s.lines().any(|l| l == "Cpus_allowed_list:\t0"), "{s}");
            assert!(pin_thread(5000).is_err());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn vcpu_thread_is_the_first_thread_id() {
        let r = r#"{"return": [{"thread-id": 101, "qom-type": "IvyBridge-v2-x86_64-cpu", "props": {"core-id": 0, "thread-id": 0, "socket-id": 0}, "qom-path": "/machine/unattached/device[0]", "cpu-index": 0, "target": "x86_64"}]}"#;
        assert_eq!(vcpu_thread(r), Ok(101));
        let two =
            r#"{"return": [{"thread-id": 1, "cpu-index": 0}, {"thread-id": 2, "cpu-index": 1}]}"#;
        assert!(vcpu_thread(two).unwrap_err().contains("one vCPU"));
        assert_eq!(vcpu_threads(two), Ok(vec![1, 2]));
        let four = r#"{"return": [{"thread-id": 103, "props": {"core-id": 0, "thread-id": 0}, "cpu-index": 0}, {"thread-id": 104, "props": {"core-id": 1, "thread-id": 0}, "cpu-index": 1}, {"thread-id": 105, "props": {"thread-id": 0}, "cpu-index": 2}, {"thread-id": 106, "props": {"thread-id": 0}, "cpu-index": 3}]}"#;
        assert_eq!(vcpu_threads(four), Ok(vec![103, 104, 105, 106]));
        assert!(vcpu_thread(r#"{"return": []}"#).is_err());
    }

    #[test]
    fn gpa_is_hex_or_decimal_and_page_aligned() {
        assert_eq!(parse_gpa("0x198a000"), Ok(0x198a000));
        assert_eq!(parse_gpa("8192"), Ok(8192));
        assert!(parse_gpa("0x198a001").unwrap_err().contains("page aligned"));
        assert!(parse_gpa("0xzz").is_err());
    }
}
