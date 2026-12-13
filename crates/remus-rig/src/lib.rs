//! Local namespace rig (PRD "Two rigs"): primary, standby, witness and
//! client namespaces joined through a switch namespace, link cuts at the
//! switch, per-link captures, kill, and seed -> schedule.
//!
//! Pure core: [`schedule`], [`topology`], [`pcap`], [`capture`], [`qemu`],
//! [`qmp`] (its parsing; the socket IO is thin),
//! [`trigger`]. IO shell: [`holder`] (outside), [`vm`] (QEMU binary, guest
//! image, KVM smoke), [`rig`] and [`scenarios`]
//! (inside the holder), [`selftest`] (outside, drives the rest).

pub mod artifacts;
pub mod capture;
pub mod gate;
pub mod gate_scenarios;
pub mod holder;
pub mod pcap;
pub mod qemu;
pub mod qmp;
pub mod rig;
pub mod scenarios;
pub mod schedule;
pub mod selftest;
pub mod topology;
pub mod trigger;
pub mod vm;
