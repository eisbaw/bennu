//! One failover by the node agents with a fault around it.
//!
//! A full log file system (TASK-0164): `node-log-full` and its red
//! control `node-log-full-complete`. Both nodes run the node agent, each
//! with its `dir` (the node log and
//! the roles' logs: `supervisor.log`, `gate.log`, `receiver.log`, their
//! stderr) on a small tmpfs of its own. A client connection runs
//! transactions; on ack [`FILL_ACK`] the rig fills both tmpfs to the last
//! byte, so every later log write fails `ENOSPC`. On ack [`KILL_ACK`] it
//! pulls the primary's power; the standby's detector, the witness's grant
//! and the promotion follow, all writing logs that cannot be written.
//!
//! - `node-log-full`: the nodes run their default policy, bounded
//!   (`crate::evlog`): the checker must say PASS, and each node's stderr
//!   (outside the full tmpfs) must show its role's log write failing, so
//!   the plant bit.
//! - `node-log-full-complete`: the nodes are configured `logs complete`
//!   (the rig's policy): the first failed write ends the supervisor, the
//!   gate holds, and the run must not pass; the error must name the full
//!   file system.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use bennu_harness::manifest::Manifest;

use crate::cycles::{check, no_rig_promotion, observe, round_dir, wait_running};
use crate::nodes;
use crate::poc::SUPERVISOR_TIMEOUT;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{
    HoldAt, POSITIVE_REPLY_TIMEOUT_MS, ensure, fresh_nonce, harness, journey_setup_with,
    query_node, say, spawn_journey_client, wait_kill_ack,
};
use crate::topology::{self as topo, GUEST_IP, PRIMARY, STANDBY};

/// The ack after which the log file systems are filled, the kill's, and
/// the transactions after it.
const FILL_ACK: u64 = 10;
const KILL_ACK: u64 = 40;
const AFTER_KILL: u64 = 30;
/// Each node's log tmpfs.
const LOG_TMPFS: &str = "8m";
/// Bounds kill -> the standby's QEMU running.
const PROMOTED_BOUND: Duration = Duration::from_secs(10);
/// What a failed log write says ([`crate::evlog`]'s report, or a
/// supervisor's error under the complete policy).
const NO_SPACE: &str = "No space left on device";

pub fn run(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let complete = match scenario {
        "node-log-full" => false,
        "node-log-full-complete" => true,
        _ => return Err(format!("{scenario}: not a node-log-full journey")),
    };
    let sched = journey_setup_with(out, seed, scenario, POSITIVE_REPLY_TIMEOUT_MS, HoldAt::None, |s| {
        s.faults.clear();
        s.kill_after_ack = KILL_ACK;
        s.transactions = KILL_ACK + AFTER_KILL;
    })?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let knobs = crate::qemu::Knobs::default();
    let tmpfs = knobs.machine.tmpfs_size();
    let mut logs = Vec::new();
    for node in [PRIMARY, STANDBY] {
        let ram = rig.mount_tmpfs_sized(&format!("{node}-ram"), &tmpfs)?;
        let dir = rig.mount_tmpfs_sized(&format!("{node}-logs"), LOG_TMPFS)?;
        let spec = nodes::Spec {
            node,
            role: if node == PRIMARY { crate::node::Role::Primary } else { crate::node::Role::Standby },
            ram_dir: &ram,
            knobs,
            supervise: Vec::new(),
            receive: Vec::new(),
            extra: if complete { vec!["logs complete".into()] } else { Vec::new() },
            log_dir: Some(&dir),
        };
        nodes::write(&rig, out, &spec)?;
        logs.push(dir);
    }
    let agent = rig.start_fence_agent(false)?;
    rig.mount_tmpfs("witness-state")?;
    let _wit = crate::fence::start_witness(&mut rig, out, crate::fence::witness_addr(), agent, None, "")?;
    crate::fence::log_lease(&mut rig, out)?;
    let mut standby = nodes::start(&mut rig, out, STANDBY)?;
    standby.wait_line("listening", SUPERVISOR_TIMEOUT).map_err(|e| format!("{STANDBY} node: {e}"))?;
    let t0 = Instant::now();
    let mut primary = nodes::start(&mut rig, out, PRIMARY)?;
    rig.wait_booted(PRIMARY, GUEST_IP, knobs, t0)?;
    let ready = primary.wait_line("ready", SUPERVISOR_TIMEOUT)?;
    say(&format!("{scenario}: both nodes up; {PRIMARY}: {ready}"));
    let dir = round_dir(out, "failover")?;
    let log_from = rig.switch_log(&dir.join("rig.log"))?;
    let manifest = Manifest {
        nonce: fresh_nonce(&harness)?,
        min_acks_before_kill: KILL_ACK,
        primary: PRIMARY.into(),
        standbys: vec![STANDBY.into()],
        links: topo::links_of(PRIMARY).into_iter().map(|l| (l, PRIMARY.to_string())).collect(),
        crash_point: None,
        expect: None,
    };
    write_new(&dir.join("manifest"), &manifest.render())?;
    let mut client = spawn_journey_client(&mut rig, &harness, &dir, &manifest, &sched, POSITIVE_REPLY_TIMEOUT_MS, None)?;
    let mut fill = sched.clone();
    fill.kill_after_ack = FILL_ACK;
    wait_kill_ack(&mut rig, &mut client, &dir, &fill)?;
    for d in &logs {
        let n = fill_up(d)?;
        say(&format!("{scenario}: filled {} with {n} bytes", d.display()));
    }
    let trigger = match wait_kill_ack(&mut rig, &mut client, &dir, &sched) {
        Ok(t) => t,
        Err(e) if complete => {
            // The red control: the gate held for good.
            let _ = client.kill();
            let _ = client.wait();
            let err = node_stderr(out, PRIMARY)?;
            ensure(err.contains(NO_SPACE), || {
                format!("complete logs: the client stalled ({e}), but {PRIMARY}'s node names no full file system:\n{err}")
            })?;
            say(&format!(
                "{scenario}: complete logs: the client stalled before ack {KILL_ACK} ({e}); {PRIMARY}'s node ended its role on the full file system"
            ));
            for h in [&mut primary, &mut standby] {
                crate::rig::stop_tree(h.child())?;
            }
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    let mut observed = Vec::new();
    observe(&mut rig, STANDBY, &mut observed)?;
    let kill_t = rig.kill_node_frozen(PRIMARY, Some(trigger.seq))?;
    crate::rig::stop_tree(primary.child()).map_err(|e| format!("{PRIMARY} node: {e}"))?;
    let promoted_t = wait_running(&mut rig, STANDBY, &mut observed, PROMOTED_BOUND)?;
    let st = client.wait().map_err(|e| format!("client wait: {e}"))?;
    query_node(&mut rig, &harness, &dir, STANDBY, None)?;
    say(&format!(
        "{scenario}: {PRIMARY} killed on ack {}, {STANDBY} running {} ms later; client {st}",
        trigger.seq,
        (promoted_t - kill_t) / 1_000_000
    ));
    // The promoted node serves on as the sole primary (its supervisor
    // writes to the full file system too): its agent must still run.
    std::thread::sleep(Duration::from_secs(1));
    ensure(standby.child().try_wait().map_err(|e| e.to_string())?.is_none(), || {
        format!("{STANDBY}'s node ended after the promotion:\n{}", node_stderr(out, STANDBY).unwrap_or_default())
    })?;
    let seen = rig.stop_captures()?;
    rig.write_guest_frames_window(&seen, &[PRIMARY, STANDBY], &dir, (log_from, None))?;
    let (exit, text) = check(&harness, &dir)?;
    crate::rig::stop_tree(standby.child())?;
    no_rig_promotion(out)?;
    say(&format!("{scenario}: exit {exit:?}\n{text}"));
    if complete {
        ensure(exit != Some(0), || format!("complete logs on a full file system passed:\n{text}"))?;
        return Ok(());
    }
    ensure(exit == Some(0), || format!("bounded logs on a full file system: not PASS (exit {exit:?}):\n{text}"))?;
    // Not vacuous: both roles' logs failed to write, and said so.
    for (node, role) in [(PRIMARY, "supervisor"), (STANDBY, "receiver")] {
        let err = node_stderr(out, node)?;
        ensure(err.lines().any(|l| l.contains(&format!("{role}: ")) && l.contains(NO_SPACE)), || {
            format!("plant void: {node}'s {role} reported no failed log write:\n{err}")
        })?;
    }
    say(&format!(
        "{scenario}: bounded logs: the supervisor and the receiver wrote into a full file system, said so, and served on"
    ));
    Ok(())
}

/// Fill the file system of `dir` to the last byte; returns the bytes
/// written. Fails if it never fills (the plant would be void).
fn fill_up(dir: &Path) -> Result<u64> {
    let p = dir.join("filler");
    let mut f = fs::File::create(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let chunk = vec![0xa5u8; 64 << 10];
    let mut n = 0u64;
    loop {
        match f.write(&chunk) {
            Ok(0) => break,
            Ok(k) => n += k as u64,
            Err(e) if e.raw_os_error() == Some(28) => break,
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
        ensure(n < 1 << 30, || format!("{}: never filled", dir.display()))?;
    }
    // The last partial page too.
    while f.write(&[0u8]).is_ok_and(|k| k == 1) {
        n += 1;
    }
    Ok(n)
}

/// The node agent's stderr in the run directory (its roles' stderr lines
/// are copied there).
fn node_stderr(out: &Path, node: &str) -> Result<String> {
    crate::poc::read(out, &format!("node-{node}.stderr"))
}
