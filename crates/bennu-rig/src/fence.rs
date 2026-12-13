//! Witness and fence journeys (TASK-0066, PRD milestone 4): at most one
//! node serves under a partition. The shipping path (`poc-c-production`:
//! fused cuts, delta device state, the standby's detector), plus a witness
//! (`witness.rs`) in the witness namespace and a fence agent in the switch
//! namespace. The standby's detector, on lost heartbeats, stops acking,
//! claims term 2 from the witness carrying term 1, and promotes only once
//! granted; the witness grants only after the fence agent cut the
//! primary's switch ports. The primary keeps running: the authority change
//! is the `fence primary` line, the fault the triggered `link-down`.
//!
//! - `fence-partition`: the replication link is cut on ack K. Detect,
//!   fence, grant, promote; PASS. Then the witness is restarted and must
//!   refuse a second term 2 (`witness-restart`).
//! - `fence-grant-before-fence`: planted witness, grants first and fences
//!   [`crate::witness::PLANT_FENCE_DELAY`] later: the standby's RARP
//!   precedes the fence, FAIL `promoted-before-kill`.
//! - `fence-delayed-ack`: the in-flight ack the fence exists for. The
//!   client holds after ack K; everything the replication link carries
//!   toward the primary is delayed [`ACK_DELAY`] (far above the detection
//!   timeout); the client sends its last transaction; once the standby
//!   committed (and acked) the batch holding its reply, the replication
//!   link is cut. The ack, already in the delay queue, still reaches the
//!   primary after the standby promoted, and the primary releases the
//!   reply. With the fence the primary's uplink is cut by then: PASS, its
//!   late frames undelivered. `-no-fence`: the planted agent cuts nothing,
//!   the late frames are delivered: FAIL `two-emitters primary standby`.
//! - `fence-standby-killed`: the standby's power is pulled on ack K. The
//!   primary has no unprotected mode: without acks it releases nothing
//!   more and the client times out (an outage). No authority change, so
//!   the checker says INVALID `no-kill`; the rig checks the outage.
//! - `fence-witness-unreachable`: the standby's witness link is cut, then
//!   the replication link on ack K. The standby detects, cannot claim, and
//!   does not promote; INVALID `no-kill`; the rig checks the standby never
//!   emitted and never promoted.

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
    DETECT_PROMOTE_TIMEOUT, DETECT_TIMEOUT_MS, POLL, RAM, SUPERVISOR_TIMEOUT, SupArgs,
    detected_promotion, epoch_records, heartbeat_addr, install_gate, judge_gate, observe_promotion,
    read, rig_did_not_promote, start_receiver, start_resident, start_supervisor,
    wait_receiver_line,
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
    DelayedAck {
        fence: bool,
    },
    /// `unprotected`: planted, the primary releases without acks once the
    /// standby is gone (`--plant early-release`, armed before the kill):
    /// the outage check must catch it.
    StandbyKilled {
        unprotected: bool,
    },
    WitnessUnreachable,
}

/// The delayed-ack plant's delay toward the primary: far above the
/// detection timeout and above fault -> promoted (RARP) plus the client's
/// first retransmit and the query, so the primary's late release lands
/// after the run's last frame it could disturb. Measured fault -> RARP was
/// well under 300 ms on a loaded host.
pub const ACK_DELAY: Duration = Duration::from_millis(1500);
/// The client's reply timeout in the outage cases: nothing answers, so
/// it only bounds the run.
const OUTAGE_REPLY_TIMEOUT_MS: u64 = 2000;
/// Grace after the standby's kill for an ack it sent just before: a
/// release in that window is the last acked epoch, not output without an
/// ack.
const OUTAGE_GRACE: Duration = Duration::from_millis(50);
/// The term the primary serves under from the start (the witness's
/// initial lease).
const FIRST_TERM: u64 = 1;

pub fn run(out: &Path, seed: u64, scenario: &str, case: Case) -> Result<()> {
    let want = journey_case(JOURNEY_EXPECTED, scenario)?;
    let outage = matches!(case, Case::StandbyKilled { .. } | Case::WitnessUnreachable);
    let reply_timeout_ms = if outage {
        OUTAGE_REPLY_TIMEOUT_MS
    } else {
        POSITIVE_REPLY_TIMEOUT_MS
    };
    let delayed = matches!(case, Case::DelayedAck { .. });
    let hold = if delayed {
        HoldAt::KillAck
    } else {
        HoldAt::None
    };
    let sched = journey_setup_with(out, seed, scenario, reply_timeout_ms, hold, |s| {
        if delayed {
            // The transaction after K is the one whose ack is delayed, and
            // the last: nothing the client sends later can meet the
            // primary's late release.
            s.transactions = s.kill_after_ack + 1;
        }
    })?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let primary_ram = rig.mount_tmpfs("primary-ram")?;
    let standby_ram = rig.mount_tmpfs("standby-ram")?;
    let (primary_file, standby_file) = (primary_ram.join(RAM), standby_ram.join(RAM));
    let knobs = crate::qemu::Knobs::default();
    let boot = rig.boot_vm(PRIMARY, GUEST_IP, GUEST_MAC, knobs, Some(&primary_file))?;
    let gate_kind = crate::supervisor::GateKind::Queue;
    let (install_t, emitter) = install_gate(&mut rig, gate_kind, false)?;
    rig.gate_hand_over()?;
    let manifest = fence_manifest(out, &harness, &sched, case)?;
    if sched.repl_netem.delay_us > 0 {
        rig.netem("primary-repl", sched.repl_netem.delay_us)?;
    }
    let resident_t = start_resident(&mut rig, out, &standby_file, knobs)?;
    let agent = rig.start_fence_agent(case == Case::DelayedAck { fence: false })?;
    let witness_at = SocketAddr::from((
        topo::addr(WITNESS, topo::Segment::Wit).expect("the witness has an address"),
        WITNESS_PORT,
    ));
    let plant = (case == Case::GrantBeforeFence).then_some("grant-before-fence");
    rig.mount_tmpfs("witness-state")?;
    let mut wit = start_witness(&mut rig, out, witness_at, agent, plant, "")?;
    let (hb_at, hb_timeout) = (heartbeat_addr(), DETECT_TIMEOUT_MS.to_string());
    let standby_vm = out
        .join(format!("vm-{STANDBY}"))
        .to_string_lossy()
        .into_owned();
    let (wit_s, term) = (witness_at.to_string(), FIRST_TERM.to_string());
    let receiver_args = [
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
    ];
    let mut recv = start_receiver(
        &mut rig,
        out,
        &standby_ram,
        Some(&standby_file),
        &receiver_args,
    )?;
    let sup_args = SupArgs {
        ram: Some(&primary_file),
        capture: Some("cut"),
        plant: (case == Case::StandbyKilled { unprotected: true }).then_some("early-release"),
        // The delayed ack needs the one cut the reply triggers, and no
        // background cut whose ack would be the one delayed instead.
        policy: delayed.then_some("output"),
        gate: Some(gate_kind.word()),
        epochs: None,
        reference: None,
        victim: None,
        keep_dev: None,
        keep_ram: None,
        crash_point: None,
        heartbeat: true,
        fuse: true,
    };
    let mut sup = start_supervisor(&mut rig, out, &primary_ram, &sup_args)?;
    let first = sup.wait_line("ready", SUPERVISOR_TIMEOUT)?;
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
    let trigger = match wait_kill_ack(&mut rig, &mut client, out, &sched) {
        Ok(a) => a,
        Err(e) => return Err(sup.explain(e)),
    };
    // The fault, on ack K.
    let mut delayed_epoch = None;
    let fault_t = match case {
        Case::Partition | Case::GrantBeforeFence => rig.cut_on_ack("primary-repl", trigger.seq)?,
        Case::WitnessUnreachable => {
            rig.cut("standby-wit")?;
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
            recv.kill()
                .and_then(|()| recv.wait().map(drop))
                .map_err(|e| format!("kill receiver: {e}"))?;
            t
        }
        Case::DelayedAck { .. } => {
            let (e, t) = delay_then_partition(&mut rig, out, &release, trigger.seq)?;
            delayed_epoch = Some(e);
            t
        }
    };
    say(&format!(
        "{scenario}: fault on ack {} at {fault_t}",
        trigger.seq
    ));
    let promotes = !outage;
    let promotion = if promotes {
        Some(detected_promotion(out, &mut recv, &standby_ram)?)
    } else {
        None
    };
    if case == Case::WitnessUnreachable {
        // A claim was tried and failed; the detector holds, unpromoted.
        let l = wait_receiver_line(out, "claim-failed", DETECT_PROMOTE_TIMEOUT)?;
        say(&format!("{scenario}: receiver {l}"));
        ensure(
            recv.try_wait().map_err(|e| e.to_string())?.is_none(),
            || "the receiver ended although the witness was unreachable".into(),
        )?;
    }
    let status = client.wait().map_err(|e| format!("client wait: {e}"))?;
    say(&format!("{scenario}: client {status}"));
    if promotes {
        query_node(&mut rig, &harness, out, STANDBY, None)?;
    }
    // The delayed ack reaches the primary, which then releases the reply:
    // wait for that release before the captures stop, so its frames are
    // in the evidence.
    let late = match delayed_epoch {
        Some(e) => Some(wait_release(out, e, ACK_DELAY * 4)?),
        None => None,
    };
    let seen = rig.stop_captures()?;
    rig.write_guest_frames(&seen, &[PRIMARY, STANDBY])?;
    let rarp = if promotes {
        Some(observe_promotion(&mut rig, &seen)?)
    } else {
        None
    };
    let st = sup.end()?;
    say(&format!("{scenario}: supervisor {st}"));
    let (gate_text, gate_exit) = judge_gate(&rig, &harness, out, &emitter, install_t)?;
    say(&format!(
        "{scenario}: gate oracle (information): exit {gate_exit:?}\n{gate_text}"
    ));
    judge_journey(out, &harness, &want, promotes)?;
    ensure(resident_t < fault_t, || {
        "the resident standby started after the fault".into()
    })?;
    let fence_t = fence_stamp(&read(out, "rig.log")?);
    match case {
        Case::Partition | Case::DelayedAck { fence: true } => {
            rig_did_not_promote(out)?;
            let f = fence_t.ok_or("no 'fence primary' in rig.log")?;
            let r = rarp.expect("promoted");
            ensure(f < r, || {
                format!("fence at {f}, RARP at {r}: not fenced first")
            })?;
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
    match case {
        Case::StandbyKilled { unprotected: false } => outage_check(out, &seen, fault_t)?,
        Case::StandbyKilled { unprotected: true } => match outage_check(out, &seen, fault_t) {
            Err(e) if e.contains("output without an ack") => {
                say(&format!(
                    "{scenario}: the outage check caught the plant: {e}"
                ));
            }
            r => return Err(format!("plant not caught by the outage check: {r:?}")),
        },
        Case::WitnessUnreachable => {
            let log = read(out, "receiver.log")?;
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
    if let Some((p, heard)) = &promotion {
        let text = render_timing(
            &read(out, "receiver.log")?,
            fault_t,
            heard.recv_t,
            fence_t,
            p.promoted,
            rarp.expect("promoted"),
            // After the RARP: an ack just after the fault can be a reply the
            // primary released before the cut took effect.
            next_ack(out, rarp.expect("promoted"))?,
        )?;
        write_new(&out.join("fence-timing"), &text)?;
        say(&format!("{scenario}: timing\n{text}"));
    }
    if case == Case::Partition {
        witness_restart(&mut rig, out, &mut wit, witness_at, agent)?;
    }
    Ok(())
}

/// The manifest, with the case's outcome declared before the run. The
/// outage cases declare none: they have no authority change, so the
/// checker cannot judge an outcome (INVALID `no-kill`).
fn fence_manifest(
    out: &Path,
    harness: &Path,
    sched: &crate::schedule::Schedule,
    case: Case,
) -> Result<Manifest> {
    let expect = match case {
        Case::StandbyKilled { .. } | Case::WitnessUnreachable => None,
        _ => Some(Expect {
            promoted: Some(STANDBY.into()),
            emitters: vec![STANDBY.into()],
            serving: Some(STANDBY.into()),
        }),
    };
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
fn start_witness(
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

/// The delayed-ack plant, from the client's hold after ack K: delay what
/// the replication link carries toward the primary, release the client
/// for its last transaction, wait until the standby committed the batch
/// holding the reply (its ack is then in the delay), and cut the
/// replication link as the fault on ack K. Returns that epoch and the
/// fault's stamp.
fn delay_then_partition(rig: &mut Rig, out: &Path, release: &Path, k: u64) -> Result<(u64, u64)> {
    let us = u64::try_from(ACK_DELAY.as_micros()).map_err(|e| e.to_string())?;
    rig.delay_toward_node("primary-repl", us)?;
    rig.event(|t| RigEvent::Note {
        t,
        text: format!("delay primary-repl toward {PRIMARY} {us} us (acks in flight)"),
    })?;
    let before = committed(&read(out, "receiver.log")?).last().copied();
    write_new(release, "released\n")?;
    let deadline = Instant::now() + SUPERVISOR_TIMEOUT;
    let e = loop {
        if let Some(&e) = committed(&read(out, "receiver.log")?)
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
        text: format!("standby committed epoch {e}; its ack is in the delay"),
    })?;
    Ok((e, rig.cut_on_ack("primary-repl", k)?))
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

/// The `fence <primary>` stamp of a rig log. Pure.
fn fence_stamp(rig_log: &str) -> Option<u64> {
    rig_log.lines().find_map(|l| {
        let mut w = l.split(' ');
        let t = w.next()?.parse().ok()?;
        (w.next() == Some("fence") && w.next() == Some(PRIMARY)).then_some(t)
    })
}

/// Guest frames the primary's links carried (captured in front of the
/// cut, delivered or not) at or after `t`. Pure.
fn primary_frames_after(seen: &[Seen], t: u64) -> usize {
    seen.iter()
        .filter(|s| s.node == PRIMARY && s.t >= t && s.headers.src_mac == GUEST_MAC)
        .count()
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
            "after the standby's kill the primary emitted {late} guest frame(s) (beyond {} ms), \
             client end {end:?}: output without an ack",
            OUTAGE_GRACE.as_millis()
        )
    })?;
    say(&format!(
        "outage, as wanted: no guest frame from {PRIMARY} after the standby's kill, client \
         timed out"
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
    let ms = |t: Option<u64>| {
        t.map_or("none".to_string(), |t| {
            format!("{:.1}", (t as i128 - fault_t as i128) as f64 / 1e6)
        })
    };
    Ok(format!(
        "fault-to-last-heartbeat-ms {}\nfault-to-detected-ms {}\nfault-to-fenced-ms {}\n\
         fault-to-granted-ms {}\nfault-to-cont-ms {}\nfault-to-promoted-rarp-ms {}\n\
         fault-to-next-reply-ms {}\n",
        ms(Some(last_heartbeat)),
        ms(Some(detected)),
        ms(fence_t),
        ms(Some(granted)),
        ms(Some(cont_t)),
        ms(Some(rarp_t)),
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
pub fn claim_cli(at: SocketAddr, term: u64, node: &str) -> Result<()> {
    let r = witness::request(
        at,
        &format!("claim {term} {node}"),
        witness::FENCE_TIMEOUT * 2,
    )?;
    print!("{r}");
    Ok(())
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
        assert_eq!(fence_stamp(rig), Some(11));
        assert_eq!(fence_stamp("bennu-rig-log 3\n12 fence standby\n"), None);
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
