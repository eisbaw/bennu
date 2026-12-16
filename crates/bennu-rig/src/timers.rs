//! Every timer of detection, the witness and re-protection, in one table
//! (TASK-0161). They depend on each other by value (the witness's holder
//! timeout is the standby's detection timeout; the probe is sent its
//! deadline ahead of that timeout), so they are defined here, once, and
//! the modules that use them refer here.
//!
//! | timer | value | who waits | what it bounds |
//! |---|---|---|---|
//! | [`HEARTBEAT`] | 10 ms | supervisor | period of both heartbeat senders |
//! | [`HOLDER_TIMEOUT`] | 50 ms | standby, witness | silence before a claim; before a grant to another node; an ack slower than it reads the lease first |
//! | [`PROBE_DEADLINE`] | 10 ms | standby | the ICMP probe's answer; sent this long before the timeout expires |
//! | [`SILENT_BOUND`] | 200 ms | standby | silence an answering kernel may cover (a hung supervisor) |
//! | [`QEMU_STALL`] | 200 ms | standby | a liveness query QEMU leaves unanswered |
//! | [`UPLINK_DOWN`] | 50 ms | supervisor | its client uplink's carrier down before it steps down (its heartbeats say so) |
//! | [`FENCE_TIMEOUT`] | 2 s | witness | the fence agent's confirmation; a standby's claim waits twice that |
//! | [`SOLE_CLAIM`] | 300 ms | supervisor | its sole claim and its lease reads at the witness |
//! | [`UNPROTECTED_AFTER`] | 1 s | supervisor | a batch's wait for its ack before the sole claim; the re-ask period |
//! | [`REPROTECT_RETRY`] | 150 ms | supervisor | period of the tries for a standby while unprotected |
//! | [`REPROTECT_CONNECT`] | 200 ms | supervisor | one such try's connect |
//! | [`REPROTECT_HELLO`] | 2 s | supervisor | one such try's hello answer |
//! | [`LEASE_POLL`] | 250 ms | standby | lease reads of a standby whose stream ended |

use std::time::Duration;

/// The supervisor's heartbeat period, both senders: below the client's
/// 200 ms RTO floor with [`HOLDER_TIMEOUT`] (hyp H-34384181).
pub const HEARTBEAT: Duration = Duration::from_millis(10);
/// The standby's detection timeout, and how long the witness must not
/// have heard the holder before it grants another node's claim.
pub const HOLDER_TIMEOUT: Duration = Duration::from_millis(50);
/// How long the detector's probe may take to be answered. It is sent this
/// long before [`HOLDER_TIMEOUT`] expires (TASK-0159), so the answer, or
/// its absence, is known at the expiry: no wait added to a failover.
pub const PROBE_DEADLINE: Duration = Duration::from_millis(10);
/// How long a primary whose kernel answers the probe may stay silent
/// before the standby claims anyway: above the longest sender stall
/// measured under host load (130 ms, TASK-0114). Bounds failover for a
/// hung supervisor.
pub const SILENT_BOUND: Duration = Duration::from_millis(200);
/// A heartbeat reporting QEMU this long on an unanswered liveness query
/// is a hung QEMU.
pub const QEMU_STALL: Duration = SILENT_BOUND;
/// How long the primary's client uplink may lose its carrier before its
/// supervisor steps down and says so in its heartbeats (`uplink.rs`): a
/// flap shorter than this is ridden out. Failover on a dead uplink then
/// takes this plus a heartbeat period plus the fence.
pub const UPLINK_DOWN: Duration = HOLDER_TIMEOUT;
/// How long the witness waits for the fence agent's confirmation before
/// it refuses the claim. On the rig a fence is one spawned `tc`, which
/// took up to 140 ms on a loaded host.
pub const FENCE_TIMEOUT: Duration = Duration::from_millis(2000);
/// The supervisor's sole claim and its lease reads (TASK-0161): the
/// witness answers the holder at once (no fence), so this bounds a round
/// trip, not a fence. It was [`FENCE_TIMEOUT`], which made every try
/// against an unreachable witness cost 2 s.
pub const SOLE_CLAIM: Duration = Duration::from_millis(300);
/// `--unprotected-after` unless given (PRD decision 15).
pub const UNPROTECTED_AFTER: Duration = Duration::from_millis(1000);
/// `--reprotect-ms` unless given (TASK-0138, TASK-0161): a standby node
/// that comes back waits at most this for its seed to start.
pub const REPROTECT_RETRY: Duration = Duration::from_millis(150);
/// Bounds one connection attempt to a standby while unprotected: its node
/// may be down, and a connect to a dead address waits for the SYN timeout.
pub const REPROTECT_CONNECT: Duration = Duration::from_millis(200);
/// Bounds the hello's answer on a re-protection attempt.
pub const REPROTECT_HELLO: Duration = Duration::from_secs(2);
/// How often a standby whose stream ended asks the witness for its lease.
pub const LEASE_POLL: Duration = Duration::from_millis(250);
