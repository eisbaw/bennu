//! Local namespace rig (PRD "Two rigs"): primary, standby, witness and
//! client namespaces joined through a switch namespace, link cuts at the
//! switch, per-link captures, kill, and seed -> schedule.
//!
//! Pure core: [`schedule`], [`topology`], [`pcap`], [`capture`], [`qemu`],
//! [`qmp`] (its parsing; the socket IO is thin), [`trigger`], [`gate`],
//! [`checkpoint`] (PoC-A protocol), [`poc_report`]. IO shell: [`holder`]
//! (outside), [`vm`] (QEMU binary, guest image, KVM smoke), [`rig`],
//! [`gate_io`], [`scenarios`] and [`poc`] (inside the holder), the PoC-A
//! processes [`supervisor`] and [`receiver`], [`selftest`] (outside,
//! drives the rest); the witness and fence agent [`witness`] (pure
//! lease decision, thin IO).

pub mod archive;
pub mod artifacts;
pub mod bench;
pub mod capture;
pub mod checkpoint;
pub mod cli;
pub mod crashpoint;
pub mod cycles;
pub mod delta;
pub mod detect;
pub mod devdelta;
pub mod end;
pub mod evlog;
pub mod fence;
pub mod forge;
pub mod gate;
pub mod gate_io;
pub mod gate_scenarios;
pub mod hold_split;
pub mod holder;
pub mod journal;
pub mod mapping;
pub mod netem;
pub mod netlink;
pub mod node;
pub mod nodefault;
pub mod nodes;
pub mod oracle;
pub mod pcap;
pub mod phase;
pub mod pinger;
pub mod poc;
pub mod poc_report;
pub mod poci;
pub mod policy;
pub mod probe;
pub mod profile;
pub mod promote;
pub mod qemu;
pub mod qmp;
pub mod receiver;
pub mod rejoin;
pub mod reprotect;
pub mod rig;
pub mod rtprio;
pub mod scenarios;
pub mod schedule;
pub mod selftest;
pub mod status;
pub mod supervisor;
pub mod tcpopt;
pub mod timers;
pub mod topology;
pub mod trigger;
pub mod tunnel;
pub mod uplink;
pub mod vm;
pub mod waterlevel;
pub mod weather;
pub mod witness;

/// Whether this build has the rig's planted bugs and faults (the `plants`
/// feature, on by default; the shipping package builds without it). Plant
/// branches test this constant first, so without the feature they fold
/// away: `just release-check` finds none of their log words in the binary.
pub const PLANTS: bool = cfg!(feature = "plants");

/// What a build without plants says when one is asked for.
pub const NO_PLANTS: &str = "this build has no plants (built without the plants feature)";
