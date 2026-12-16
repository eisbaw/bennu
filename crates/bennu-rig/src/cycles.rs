//! Failover after failover, the nodes alone (TASK-0138 AC 1 and 2):
//! `failover-cycles` and its plant `failover-cycles-ignore-lease`.
//!
//! Both nodes run the node agent (`node.rs`). A round: a fresh client
//! connection runs transactions against the guest; on its ack K the rig
//! pulls the current primary's power (its QEMU frozen, `kill`, links cut,
//! the agent's process group killed). The standby's detector, the
//! witness's grant and its fence promote the standby, whose node agent
//! then starts a supervisor that serves sole holder of the new term and
//! tries the old primary's address every `--reprotect-ms`. The client
//! ends on the same connection and the promoted node is queried. Then the
//! old node comes back: the rig, the fence's owner here, lifts the fence
//! (restores every link of the node) once the witness's lease names the
//! other node, and powers the node on with its own config; its agent
//! reads the lease, comes up as a standby of the current term, and the
//! new primary seeds it (`reprotected`). Three rounds alternate the
//! roles: primary -> standby -> primary -> standby, and after the third
//! the old node returns and is re-protected too (its rig log in
//! `last-return/`, judged by no checker). The rig never
//! promotes and never starts a role's process.
//!
//! One kill per checker run, so each round is its own run directory
//! (`failover-<k>/`: manifest, client log, rig log, guest frames, query,
//! verdict), judged by `bennu-harness check --run` as any journey: the
//! rig switches its rig log after each round's query, so round k+1's
//! window holds the return of round k's victim (its still-cut links said
//! first, its QEMU watched until its receiver listens), and each round's
//! guest frames are the switch captures in its window. Each must PASS.
//! Besides, each promoted node must hold the IDs every earlier round's
//! client saw acknowledged, and the last return (judged by no checker)
//! must show no running standby and no second emitter. Before round 1
//! (boot, first seed) nothing is judged. `failover-cycles` in the run
//! directory holds the timing.
//!
//! `failover-cycles-supervisor` (TASK-0139 AC 1): each round's fault is
//! a kill -9 of the primary's supervisor, its QEMU alive. The node agent
//! does not handle a role killed: it stops its QEMU and ends, as under
//! systemd, whose unit then restarts it ([`RESTART`] later, its
//! `RestartSec`) with the same command line. The standby's detector, the
//! witness's fence and grant promote the standby. The restarted node, its
//! fence lifted by the rig as a rebooting fence would, reads the lease and
//! comes back a standby, re-protected; the second round's failover is
//! judged as the first. No operator step: the rig only kills, restarts
//! the agent and lifts the fence.
//!
//! Planted (`-ignore-lease`, AC 2): the old primary comes back ignoring
//! the lease and boots its guest as a primary (its first role only). The
//! rig polls the returning node's QEMU, sees it running and logs it as an
//! observed promotion: before the next round's kill, so that round's
//! checker says FAIL `promoted-before-kill` naming it. The system's own
//! defences show too: its gate holds (the lease names the other node), its
//! supervisor is refused by the lease (exit 4) and the node comes back as
//! a standby, re-protected.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use bennu_harness::manifest::Manifest;
use bennu_harness::rig_log::{RigEvent, Seen as Observed};
use bennu_harness::text::now_ns;

use crate::nodes::{self, peer_of};
use crate::poc::{POLL, SUPERVISOR_TIMEOUT, Supervisor, read};
use crate::qmp;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{
    HoldAt, POSITIVE_REPLY_TIMEOUT_MS, ensure, fresh_nonce, harness, journey_setup_with,
    query_node, say, spawn_journey_client, wait_kill_ack,
};
use crate::topology::{self as topo, GUEST_IP, GUEST_MAC, PRIMARY, STANDBY};

/// Failovers in a run (the plant stops after the second round's).
const ROUNDS: u32 = 3;
/// The node unit's `RestartSec` (nix/units/bennu-node.service): how long
/// after its agent ended `failover-cycles-supervisor` starts it again.
const RESTART: Duration = Duration::from_secs(5);
/// Bounds the node agent's own end after its supervisor was killed.
const NODE_END_BOUND: Duration = Duration::from_secs(10);
/// The ack each round's kill fires on, and the transactions after it.
const KILL_ACK: u64 = 30;
const AFTER_KILL: u64 = 30;
/// Bounds kill -> the standby's QEMU running, and the returning node's
/// re-protection.
const PROMOTED_BOUND: Duration = Duration::from_secs(10);
const REPROTECTED_BOUND: Duration = Duration::from_secs(30);

/// One round's stamps (CLOCK_REALTIME ns).
#[derive(Debug, Clone, Default)]
struct Round {
    killed: String,
    kill_t: u64,
    /// The promoted QEMU seen running (`query-status`).
    promoted_t: u64,
    /// The old node's power-on (links restored first), its receiver
    /// listening, the new primary's `reprotected` read; 0 for the last.
    back_t: u64,
    listening_t: u64,
    reprotected_t: u64,
    term: u64,
    /// The new primary's own count: sole start -> first released cut.
    unprotected_ms: u64,
}

pub fn run(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let (plant, rounds, sup_kill) = match scenario {
        "failover-cycles" => (false, ROUNDS, false),
        // TASK-0170: ten role changes, then the directories are counted.
        "failover-cycles-5" => (false, 5, false),
        // The plant's verdict is its second round's: it stops there.
        "failover-cycles-ignore-lease" => (true, 2, false),
        "failover-cycles-supervisor" => (false, 2, true),
        _ => return Err(format!("{scenario}: not a failover-cycles journey")),
    };
    let plant_line = plant.then_some("plant ignore-lease");
    let Pair {
        sched,
        mut rig,
        harness,
        primary,
        standby,
        witness: _wit,
    } = start_pair(out, seed, scenario, plant_line)?;
    let mut handles = [(PRIMARY, primary), (STANDBY, standby)];
    let handle = |h: &mut [(&str, Supervisor); 2], n: &str| -> usize {
        h.iter().position(|(m, _)| *m == n).expect("a data node")
    };

    let mut serving = PRIMARY;
    let mut log_from = rig.switch_log(&round_dir(out, "failover-1")?.join("rig.log"))?;
    // Nodes seen running in the current rig log's window (one `promoted`
    // line each: the rig log allows no second).
    let mut observed: Vec<&str> = Vec::new();
    let mut windows = Vec::new();
    let mut rows = Vec::new();
    for k in 1..=rounds {
        let (p, s) = (serving, peer_of(serving));
        let dir = out.join(format!("failover-{k}"));
        let manifest = Manifest {
            nonce: fresh_nonce(&harness)?,
            min_acks_before_kill: KILL_ACK,
            primary: p.into(),
            standbys: vec![s.into()],
            links: topo::links_of(p)
                .into_iter()
                .map(|l| (l, p.to_string()))
                .collect(),
            crash_point: None,
            expect: None,
        };
        write_new(&dir.join("manifest"), &manifest.render())?;
        let mut client = spawn_journey_client(
            &mut rig,
            &harness,
            &dir,
            &manifest,
            &sched,
            POSITIVE_REPLY_TIMEOUT_MS,
            None,
        )?;
        let trigger = wait_kill_ack(&mut rig, &mut client, &dir, &sched)?;
        // The standby must still be paused at the kill.
        observe(&mut rig, s, &mut observed)?;
        let i = handle(&mut handles, p);
        let (kill_t, ended) = if sup_kill {
            let t = kill_supervisor(&mut rig, out, p, &mut handles[i].1, trigger.seq)?;
            (t, Some(Instant::now()))
        } else {
            let t = rig.kill_node_frozen(p, Some(trigger.seq))?;
            crate::rig::stop_tree(handles[i].1.child()).map_err(|e| format!("{p} node: {e}"))?;
            (t, None)
        };
        let mut row = Round {
            killed: p.into(),
            kill_t,
            ..Round::default()
        };
        row.promoted_t = wait_running(&mut rig, s, &mut observed, PROMOTED_BOUND)?;
        let st = client.wait().map_err(|e| format!("client wait: {e}"))?;
        query_node(&mut rig, &harness, &dir, s, None)?;
        say(&format!(
            "{scenario}: round {k}: {p} killed on ack {}, client {st}",
            trigger.seq
        ));
        if k == rounds && plant {
            rows.push(row);
            windows.push((dir, (log_from, None)));
            break;
        }
        // The next window starts here, with the old node's return (after
        // the last round, a rig log no checker judges). Its links are
        // still cut: said first, so the window's frames are judged so.
        let next = round_dir(
            out,
            &if k < rounds {
                format!("failover-{}", k + 1)
            } else {
                "last-return".into()
            },
        )?;
        let t = rig.switch_log(&next.join("rig.log"))?;
        windows.push((dir, (log_from, Some(t))));
        log_from = t;
        observed.clear();
        for link in topo::links_of(p) {
            rig.event(|t| RigEvent::LinkDown {
                t,
                link,
                after_ack: None,
            })?;
        }
        let lease = crate::witness::read_state(read(out, "witness-state/lease")?.as_bytes())?;
        ensure(lease.holder == s, || {
            format!("round {k}: lease {lease:?} after {s} was promoted")
        })?;
        rig.event(|t| RigEvent::Note {
            t,
            text: format!(
                "fence of {p} lifted: the witness's lease is term {} held by {s}",
                lease.term
            ),
        })?;
        if let Some(ended) = ended {
            // systemd's RestartSec, from the agent's end.
            std::thread::sleep(RESTART.saturating_sub(ended.elapsed()));
        }
        row.back_t = now_ns();
        for l in topo::links_of(p) {
            rig.restore(&l)?;
        }
        let mut back = nodes::start(&mut rig, out, p)?;
        // Whatever the node does, its QEMU is watched until its receiver
        // listens: one that runs is logged as promoted (before the next
        // round's kill, which its checker then judges).
        watch_return(&mut rig, &mut back, p, &mut observed, REPROTECTED_BOUND)?;
        row.listening_t = now_ns();
        let j = handle(&mut handles, s);
        let line = handles[j].1.wait_line("reprotected", REPROTECTED_BOUND)?;
        row.reprotected_t = now_ns();
        row.term = word_after(&line, "reprotected")?;
        row.unprotected_ms = word_after(&line, "unprotected-ms")?;
        ensure(row.term == lease.term, || {
            format!(
                "round {k}: re-protected under {}, the lease is {}",
                row.term, lease.term
            )
        })?;
        let status = read(out, &format!("status-{s}"))?;
        ensure(crate::status::protected_primary(&status, row.term), || {
            format!("round {k}: {s}'s status after '{line}':\n{status}")
        })?;
        if plant {
            let refused = format!(
                "supervisor exited exit status: {}: lost the lease",
                crate::supervisor::LOST_LEASE_EXIT
            );
            ensure(
                observed.contains(&p) && nodes::log(out, p)?.contains(&refused),
                || {
                    format!(
                        "plant void: {p} not seen running ({observed:?}) or no '{refused}' in its node log"
                    )
                },
            )?;
            say(&format!(
                "{scenario}: planted {p} ran its own guest against lease {}; its supervisor was refused by the lease; back as standby",
                lease.term
            ));
        }
        say(&format!(
            "{scenario}: round {k}: {p} back as standby; {s} {line}"
        ));
        rows.push(row);
        let i = handle(&mut handles, p);
        handles[i].1 = back;
        serving = s;
    }
    let seen = rig.stop_captures()?;
    let mut verdicts = Vec::new();
    for (k, (dir, window)) in windows.iter().enumerate() {
        rig.write_guest_frames_window(&seen, &[PRIMARY, STANDBY], dir, *window)?;
        let (exit, text) = check(&harness, dir)?;
        verdicts.push((k as u32 + 1, exit, text));
    }
    if !plant {
        // The last return, judged by no checker: nobody ran but the
        // primary, and no second node delivered guest frames.
        let tail: Vec<_> = seen.iter().filter(|f| f.t >= log_from).cloned().collect();
        let two = crate::capture::two_emitters(&tail, GUEST_MAC);
        ensure(observed.is_empty() && two.is_none(), || {
            format!("last return: seen running {observed:?}, two emitters {two:?}")
        })?;
    }
    durable(&windows)?;
    for (_, h) in handles.iter_mut() {
        crate::rig::stop_tree(h.child())?;
    }
    no_rig_promotion(out)?;
    write_new(&out.join("failover-cycles"), &render(&rows))?;
    let dirs = count_dirs(out)?;
    write_new(&out.join("dirs"), &dirs)?;
    say(&format!(
        "{scenario}: directories left after {rounds} rounds:\n{dirs}"
    ));
    say(&format!("{scenario}:\n{}", render(&rows)));
    for (k, exit, text) in &verdicts {
        say(&format!("{scenario}: round {k}: exit {exit:?}\n{text}"));
    }
    if plant {
        let (_, exit, text) = verdicts.last().expect("two rounds");
        let want = format!("reason promoted-before-kill {PRIMARY} query-status at ");
        ensure(
            *exit == Some(1) && text.lines().any(|l| l.starts_with(&want)),
            || format!("plant not caught: round 2 verdict (exit {exit:?}):\n{text}"),
        )?;
        say(&format!(
            "{scenario}: the returning node serving against the lease is caught: {want}..."
        ));
    } else {
        for (k, exit, text) in &verdicts {
            ensure(*exit == Some(0), || {
                format!("round {k}: not PASS (exit {exit:?}):\n{text}")
            })?;
        }
    }
    Ok(())
}

/// A journey's two node agents, up: the primary booted and protected.
struct Pair {
    sched: crate::schedule::Schedule,
    rig: Rig,
    harness: PathBuf,
    primary: Supervisor,
    standby: Supervisor,
    /// Kept for the run's length.
    witness: (std::process::Child, String),
}

/// Configure both nodes (`primary_extra`: a line appended to the
/// primary's config), start the fence agent, the witness and both node
/// agents, and wait until the primary's guest booted and is protected.
fn start_pair(out: &Path, seed: u64, scenario: &str, primary_extra: Option<&str>) -> Result<Pair> {
    let sched = journey_setup_with(
        out,
        seed,
        scenario,
        POSITIVE_REPLY_TIMEOUT_MS,
        HoldAt::None,
        |s| {
            // No drawn link blips: the rounds' kills and returns are the faults.
            s.faults.clear();
            s.kill_after_ack = KILL_ACK;
            s.transactions = KILL_ACK + AFTER_KILL;
        },
    )?;
    let mut rig = Rig::build(out)?;
    let harness = harness(&rig)?;
    let knobs = crate::qemu::Knobs::default();
    let tmpfs = knobs.machine.tmpfs_size();
    for node in [PRIMARY, STANDBY] {
        let ram = rig.mount_tmpfs_sized(&format!("{node}-ram"), &tmpfs)?;
        let spec = nodes::Spec {
            node,
            role: if node == PRIMARY {
                crate::node::Role::Primary
            } else {
                crate::node::Role::Standby
            },
            ram_dir: &ram,
            knobs,
            supervise: Vec::new(),
            receive: Vec::new(),
            extra: primary_extra
                .filter(|_| node == PRIMARY)
                .map(String::from)
                .into_iter()
                .collect(),
            log_dir: None,
        };
        nodes::write(&rig, out, &spec)?;
    }
    let agent = rig.start_fence_agent(false)?;
    rig.mount_tmpfs("witness-state")?;
    let witness =
        crate::fence::start_witness(&mut rig, out, crate::fence::witness_addr(), agent, None, "")?;
    crate::fence::log_lease(&mut rig, out)?;
    let mut standby = nodes::start(&mut rig, out, STANDBY)?;
    standby
        .wait_line("listening", SUPERVISOR_TIMEOUT)
        .map_err(|e| format!("{STANDBY} node: {e}"))?;
    let t0 = Instant::now();
    let mut primary = nodes::start(&mut rig, out, PRIMARY)?;
    rig.wait_booted(PRIMARY, GUEST_IP, knobs, t0)?;
    let ready = primary.wait_line("ready", SUPERVISOR_TIMEOUT)?;
    say(&format!("{scenario}: both nodes up; {PRIMARY}: {ready}"));
    Ok(Pair {
        sched,
        rig,
        harness,
        primary,
        standby,
        witness,
    })
}

/// Bounds the restarted node's role choice.
const ROLE_BOUND: Duration = Duration::from_secs(10);

/// `failover-restart-now` (TASK-0176): the primary node restarted at once
/// while the lease still names it. On ack K the primary's supervisor is
/// killed with the standby's witness link cut, so the standby cannot
/// take over yet; the node agent ends (its QEMU with it) and is started
/// again at once. Once it chose its role (its node log's next `role`
/// line) the link is restored: the standby claims, the witness fences
/// the restarted node and grants, the standby promotes; the rig lifts the
/// fence once the lease names the standby, and the restarted node is
/// re-seeded (`reprotected`). Judged: its QEMU never runs from the kill
/// to the re-protection, its node log says `booted-before`, the checker
/// PASSes. Planted (`-fresh-boot`, the boot record not asked): the
/// restarted node boots a fresh guest under the old term, which the rig
/// sees running.
pub fn run_restart_now(out: &Path, seed: u64, scenario: &str) -> Result<()> {
    let plant = match scenario {
        "failover-restart-now" => false,
        "failover-restart-now-fresh-boot" => true,
        _ => return Err(format!("{scenario}: not a restart-now journey")),
    };
    let (p, s) = (PRIMARY, STANDBY);
    let Pair {
        sched,
        mut rig,
        harness,
        mut primary,
        mut standby,
        witness: _wit,
    } = start_pair(out, seed, scenario, plant.then_some("plant fresh-boot"))?;
    let dir = round_dir(out, "failover-1")?;
    let from = rig.switch_log(&dir.join("rig.log"))?;
    let manifest = Manifest {
        nonce: fresh_nonce(&harness)?,
        min_acks_before_kill: KILL_ACK,
        primary: p.into(),
        standbys: vec![s.into()],
        links: topo::links_of(p)
            .into_iter()
            .map(|l| (l, p.to_string()))
            .collect(),
        crash_point: None,
        expect: None,
    };
    write_new(&dir.join("manifest"), &manifest.render())?;
    let mut client = spawn_journey_client(
        &mut rig,
        &harness,
        &dir,
        &manifest,
        &sched,
        POSITIVE_REPLY_TIMEOUT_MS,
        None,
    )?;
    let trigger = wait_kill_ack(&mut rig, &mut client, &dir, &sched)?;
    let mut observed: Vec<&str> = Vec::new();
    observe(&mut rig, s, &mut observed)?;
    let wit_link = format!("{s}-{}", topo::Segment::Wit.name());
    rig.cut(&wit_link)?;
    let roles_before = crate::node::roles(&nodes::log(out, p)?).len();
    let kill_t = kill_supervisor(&mut rig, out, p, &mut primary, trigger.seq)?;
    // systemd with no RestartSec: the node again, at once.
    let mut back = nodes::start(&mut rig, out, p)?;
    let deadline = Instant::now() + ROLE_BOUND;
    let role = loop {
        // No QEMU yet, or a standby's paused one: seen only if it runs.
        let _ = observe(&mut rig, p, &mut observed);
        let roles = crate::node::roles(&nodes::log(out, p)?);
        if let Some((_, role, term, _)) = roles.get(roles_before) {
            break (role.clone(), *term);
        }
        ensure(Instant::now() < deadline, || {
            format!("{p} node: no role chosen within {ROLE_BOUND:?} of its restart")
        })?;
        std::thread::sleep(POLL);
    };
    say(&format!(
        "{scenario}: {p} restarted at once, chose role {} term {}",
        role.0, role.1
    ));
    if plant {
        // The fresh guest runs before any boot line: QEMU is continued at
        // once behind an open gate (the lease names the node).
        let ran = wait_running(&mut rig, p, &mut observed, PROMOTED_BOUND);
        rig.restore(&wit_link)?;
        let planted = nodes::log(out, p)?.contains(&format!("planted-fresh-boot term {}", role.1));
        ensure(ran.is_ok() && role.0 == "primary" && planted, || {
            format!(
                "plant void: {p} chose {role:?}, planted-fresh-boot logged: {planted}, its QEMU running: {ran:?}"
            )
        })?;
        say(&format!(
            "{scenario}: planted {p} booted a fresh guest under term {} while {s} held the state",
            role.1
        ));
        let _ = client.wait();
        crate::rig::stop_tree(back.child())?;
        crate::rig::stop_tree(standby.child())?;
        return Ok(());
    }
    rig.restore(&wit_link)?;
    // The restarted node is watched too, here and up to its re-seeding.
    let deadline = Instant::now() + PROMOTED_BOUND;
    let promoted_t = loop {
        let _ = observe(&mut rig, p, &mut observed);
        if observe(&mut rig, s, &mut observed).unwrap_or(false) {
            break now_ns();
        }
        ensure(Instant::now() < deadline, || {
            format!("{s} not running within {PROMOTED_BOUND:?} of the kill")
        })?;
        std::thread::sleep(POLL);
    };
    let st = client.wait().map_err(|e| format!("client wait: {e}"))?;
    query_node(&mut rig, &harness, &dir, s, None)?;
    say(&format!(
        "{scenario}: {p} killed on ack {}, {s} promoted, client {st}",
        trigger.seq
    ));
    // The witness fenced the restarted node: lifted once the lease moved.
    let lease = crate::witness::read_state(read(out, "witness-state/lease")?.as_bytes())?;
    ensure(lease.holder == s, || {
        format!("lease {lease:?} after {s} was promoted")
    })?;
    rig.event(|t| RigEvent::Note {
        t,
        text: format!(
            "fence of {p} lifted: the witness's lease is term {} held by {s}",
            lease.term
        ),
    })?;
    // The judged window ends with the kill complete (the restarted node's
    // links still cut by the witness's fence); the return is logged on.
    let until = rig.switch_log(&round_dir(out, "return")?.join("rig.log"))?;
    for l in topo::links_of(p) {
        rig.restore(&l)?;
    }
    let deadline = Instant::now() + REPROTECTED_BOUND;
    let line = loop {
        // The node replaces its standby QEMU on the resync: a closed
        // monitor is no QEMU to see, the next one is asked next time.
        let _ = observe(&mut rig, p, &mut observed);
        if let Some(l) = standby
            .poll_line("reprotected")
            .map_err(|e| format!("{s} node: {e}"))?
        {
            break l;
        }
        ensure(Instant::now() < deadline, || {
            format!("{s}: not re-protected within {REPROTECTED_BOUND:?}")
        })?;
        std::thread::sleep(POLL);
    };
    let seen = rig.stop_captures()?;
    rig.write_guest_frames_window(&seen, &[PRIMARY, STANDBY], &dir, (from, Some(until)))?;
    let (exit, verdict) = check(&harness, &dir)?;
    // The return, judged by no checker: no second node delivered guest frames.
    let tail: Vec<_> = seen.iter().filter(|f| f.t >= until).cloned().collect();
    let two = crate::capture::two_emitters(&tail, GUEST_MAC);
    ensure(two.is_none(), || format!("return: two emitters {two:?}"))?;
    say(&format!(
        "{scenario}: {s} {line}; promoted {} ms after the kill\n{verdict}",
        promoted_t.saturating_sub(kill_t) / 1_000_000
    ));
    let node_log = nodes::log(out, p)?;
    ensure(
        role.0 == "standby" && node_log.contains(&format!("booted-before term {}", role.1)),
        || format!("{p} restarted as {role:?}; its node log:\n{node_log}"),
    )?;
    ensure(!observed.contains(&p), || {
        format!("{p}'s QEMU ran after its restart: a second guest")
    })?;
    ensure(exit == Some(0), || {
        format!("not PASS (exit {exit:?}):\n{verdict}")
    })?;
    for h in [&mut back, &mut standby] {
        crate::rig::stop_tree(h.child())?;
    }
    no_rig_promotion(out)
}

/// The fault of a `failover-cycles-supervisor` round: SIGKILL `node`'s
/// supervisor (by its node log), its QEMU alive, stamped as the round's
/// kill. Its node agent must end by itself, stopping its QEMU (a killed
/// role is nothing it handles); then the guest is dead. The links stay up
/// until the witness's fence cuts them. Returns the kill's stamp.
fn kill_supervisor(
    rig: &mut Rig,
    out: &Path,
    node: &str,
    agent: &mut Supervisor,
    after_ack: u64,
) -> Result<u64> {
    let pid = crate::node::last_pid(&nodes::log(out, node)?, "supervisor")
        .ok_or_else(|| format!("node-{node}.log: no supervisor pid"))?;
    let t = rig.event(|t| RigEvent::Kill {
        t,
        node: node.into(),
        after_ack: Some(after_ack),
    })?;
    crate::rig::signal(pid, "KILL")?;
    let deadline = Instant::now() + NODE_END_BOUND;
    while crate::rig::alive(agent.child().id()) {
        ensure(Instant::now() < deadline, || {
            format!("the {node} node still runs {NODE_END_BOUND:?} after its supervisor was killed")
        })?;
        std::thread::sleep(POLL);
    }
    rig.remove_guest(node)?;
    crate::rig::stop_tree(agent.child()).map_err(|e| format!("{node} node: {e}"))?;
    rig.event(|t| RigEvent::Dead {
        t,
        node: node.into(),
    })?;
    Ok(t)
}

/// `<name>/`, created.
pub(crate) fn round_dir(out: &Path, name: &str) -> Result<PathBuf> {
    let d = out.join(name);
    fs::create_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    Ok(d)
}

/// Whether `node`'s QEMU runs, by the rig's own monitor; if so and not
/// yet in `observed`, log it as an observed promotion now.
pub(crate) fn observe<'a>(
    rig: &mut Rig,
    node: &'a str,
    observed: &mut Vec<&'a str>,
) -> Result<bool> {
    let r = rig.qmp(node, r#"{"execute": "query-status"}"#)?;
    if qmp::field(&r, "status")? != "running" {
        return Ok(false);
    }
    if !observed.contains(&node) {
        let seen = now_ns();
        rig.event(|t| RigEvent::Promoted {
            t,
            node: node.into(),
            seen: Some((Observed::QueryStatus, seen)),
        })?;
        observed.push(node);
    }
    Ok(true)
}

/// Poll `node`'s QEMU until it runs ([`observe`]); the stamp it was seen.
pub(crate) fn wait_running<'a>(
    rig: &mut Rig,
    node: &'a str,
    observed: &mut Vec<&'a str>,
    bound: Duration,
) -> Result<u64> {
    let deadline = Instant::now() + bound;
    loop {
        if observe(rig, node, observed).unwrap_or(false) {
            return Ok(now_ns());
        }
        ensure(Instant::now() < deadline, || {
            format!("{node} not running within {bound:?} of the kill")
        })?;
        std::thread::sleep(POLL);
    }
}

/// Until the returning `node`'s receiver listens, poll its QEMU (any of
/// them: the node may start several) and [`observe`] one that runs.
fn watch_return<'a>(
    rig: &mut Rig,
    back: &mut Supervisor,
    node: &'a str,
    observed: &mut Vec<&'a str>,
    bound: Duration,
) -> Result<()> {
    let deadline = Instant::now() + bound;
    loop {
        // No QEMU yet, or one being replaced: nothing to see.
        let _ = observe(rig, node, observed);
        if back
            .poll_line("listening")
            .map_err(|e| format!("{node} node: {e}"))?
            .is_some()
        {
            return Ok(());
        }
        ensure(Instant::now() < deadline, || {
            format!("{node} node: no receiver listening within {bound:?}")
        })?;
        std::thread::sleep(POLL);
    }
}

/// Each round's promoted node holds every ID acknowledged in that round
/// (its checker judged that) and in every round before it: a later
/// failover lost nothing of an earlier client's.
fn durable(windows: &[(PathBuf, (u64, Option<u64>))]) -> Result<()> {
    use bennu_harness::client_log::ClientLog;
    use bennu_harness::ids::{Difference, compare};
    use bennu_harness::query::{QueryOutcome, QueryResult};
    let file = |d: &Path, f: &str| {
        fs::read_to_string(d.join(f)).map_err(|e| format!("{}/{f}: {e}", d.display()))
    };
    for (k, (dir, _)) in windows.iter().enumerate().skip(1) {
        let q = QueryResult::parse(&file(dir, "query")?, "query").map_err(|e| e.to_string())?;
        let QueryOutcome::Records(records) = &q.outcome else {
            return Err(format!("round {}: query {:?}", k + 1, q.outcome));
        };
        for (j, (earlier, _)) in windows[..k].iter().enumerate() {
            let c = ClientLog::parse(&file(earlier, "client.log")?, "client.log")
                .map_err(|e| e.to_string())?;
            let missing: Vec<String> = compare(&c, records)
                .into_iter()
                .filter(|d| matches!(d, Difference::Missing(_)))
                .map(|d| d.line())
                .collect();
            ensure(missing.is_empty(), || {
                format!(
                    "round {}'s promoted node lacks {} ID(s) acknowledged in round {}: {}",
                    k + 1,
                    missing.len(),
                    j + 1,
                    missing[0]
                )
            })?;
        }
    }
    Ok(())
}

/// `bennu-harness check --run dir`: the exit code and the verdict, also
/// written to `dir/verdict`.
pub(crate) fn check(harness: &Path, dir: &Path) -> Result<(Option<i32>, String)> {
    let c = Command::new(harness)
        .args(["check", "--run"])
        .arg(dir)
        .output()
        .map_err(|e| format!("bennu-harness check: {e}"))?;
    let text = String::from_utf8_lossy(&c.stdout).into_owned();
    write_new(&dir.join("verdict"), &text)?;
    Ok((c.status.code(), text))
}

/// The rig sent no node a promotion command (`commands.log`).
pub(crate) fn no_rig_promotion(out: &Path) -> Result<()> {
    let cmds: Vec<String> = read(out, "commands.log")?
        .lines()
        .filter(|l| {
            [PRIMARY, STANDBY]
                .iter()
                .any(|n| l.starts_with(&format!("{n}: qmp ")))
                && [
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
    ensure(cmds.is_empty(), || format!("the rig promoted: {cmds:?}"))
}

fn word_after(line: &str, key: &str) -> Result<u64> {
    let mut w = line.split(' ');
    w.by_ref().find(|&k| k == key);
    w.next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("no number after '{key}' in '{line}'"))
}

/// Per node, what its incarnations left (TASK-0170): receiver stores on
/// its RAM tmpfs (`<node>-ram/standby-<k>`), moved-aside VM directories
/// (`vm-<node>-old*`) and role log directories (`<node>-<k>`), one line
/// `<node> stores <n> vm-old <n> role-dirs <n>` each. Fails if a count
/// passes the node's bound: one store, one old VM directory,
/// [`crate::node::ROLE_DIRS_KEPT`] role directories.
fn count_dirs(out: &Path) -> Result<String> {
    let names = |d: &Path| -> Result<Vec<String>> {
        let mut v = Vec::new();
        for e in fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))? {
            let e = e.map_err(|e| e.to_string())?;
            if e.file_type().map_err(|e| e.to_string())?.is_dir() {
                v.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        Ok(v)
    };
    let top = names(out)?;
    let mut s = String::new();
    let mut over = Vec::new();
    for node in [PRIMARY, STANDBY] {
        let stores = names(&out.join(format!("{node}-ram")))?
            .iter()
            .filter(|n| n.starts_with("standby-"))
            .count();
        let old = top
            .iter()
            .filter(|n| n.starts_with(&format!("vm-{node}-old")))
            .count();
        let roles = top
            .iter()
            .filter(|n| {
                n.strip_prefix(&format!("{node}-"))
                    .is_some_and(|k| k.parse::<u32>().is_ok())
            })
            .count();
        s.push_str(&format!(
            "{node} stores {stores} vm-old {old} role-dirs {roles}\n"
        ));
        if stores > 1 || old > 1 || roles > crate::node::ROLE_DIRS_KEPT {
            over.push(node);
        }
    }
    ensure(over.is_empty(), || {
        format!("unbounded directories on {over:?}:\n{s}")
    })?;
    Ok(s)
}

/// The timing table. Pure.
fn render(rows: &[Round]) -> String {
    let ms = |a: u64, b: u64| {
        if a == 0 || b == 0 {
            "-".to_string()
        } else {
            format!("{:.1}", b.saturating_sub(a) as f64 / 1e6)
        }
    };
    let mut s = String::from(
        "bennu-failover-cycles 1\n# round killed term kill->promoted-ms back->listening-ms \
         listening->reprotected-ms promoted->reprotected-ms new-primary-unprotected-ms\n",
    );
    for (i, r) in rows.iter().enumerate() {
        s.push_str(&format!(
            "round {} {} {} {} {} {} {} {}\n",
            i + 1,
            r.killed,
            r.term,
            ms(r.kill_t, r.promoted_t),
            ms(r.back_t, r.listening_t),
            ms(r.listening_t, r.reprotected_t),
            ms(r.promoted_t, r.reprotected_t),
            if r.reprotected_t == 0 {
                "-".to_string()
            } else {
                r.unprotected_ms.to_string()
            },
        ));
    }
    s
}
