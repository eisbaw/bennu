//! Re-protection driven by the nodes (TASK-0138, TASK-0093, TASK-0143):
//! the cycles of a `reprotect-*` fence journey (`fence.rs`, [`Reprotect`]).
//!
//! A cycle: on an ack, the standby's power is pulled (links cut, its node
//! agent with QEMU and receiver killed: the rig's fault). The primary
//! holds until its batch waited `--unprotected-after`, is granted the next
//! term as sole holder and serves on (`unprotected <T>`). Then the standby
//! node comes back as a node would boot: its links up and its node agent
//! (`node.rs`) started from the same config, which takes the term from
//! the witness's lease and brings up a fresh resident QEMU on an all-zero
//! RAM file and a receiver (logging into `standby-<k>/`). Nothing tells
//! the primary: its supervisor tries the standby's address every
//! `--reprotect-ms` (default 150 ms, `timers.rs`), says the hello of its term, and on the
//! answer seeds the new standby (`x-bennu-restart`, a live seed if
//! configured, the first cut at parent 0) and holds its output again
//! (`reprotected <T> ...`). No rig promotion: a later failover is the
//! standby's detector and the witness's grant, judged by the checker.
//!
//! In a receiver cycle (TASK-0157) the standby's receiver process is
//! killed with its links up: the first on an ack, each later one in the
//! live seed of the node that came back (once it logged the hello).
//! The stream error is the loss; the supervisor goes sole at once.
//!
//! In a witness-return cycle the standby is not lost: its receiver ends
//! resync-needed (exit 3) and its node agent starts the fresh standby by
//! itself.
//!
//! Planted (`stale-hello`): the supervisor says the hello of the term
//! before its sole grant, as an old primary that lost the lease would.
//! The new standby must refuse it naming both terms and end before it
//! writes anything (TASK-0143 AC 1).
//!
//! Planted (`same-epoch-switch`): QEMU's queue switched off without
//! closing the filling epoch E, and switched on again by lowering the
//! released watermark below E (the behaviour before the mode switch was
//! an epoch boundary). The re-protected session's first cut closes E,
//! which the open already let out: the gate oracle must refuse the log
//! (`block E: blocks go up by one`).

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::text::now_ns;

use crate::capture::Seen;
use crate::poc::{POLL, Supervisor, read, read_receiver_log};
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{ensure, say};
use crate::topology::{self as topo, GUEST_MAC, PRIMARY, STANDBY};

/// What a `reprotect-*` journey does besides the fence journey's case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reprotect {
    /// Standby losses, each followed by its node coming back.
    pub cycles: u32,
    /// Planted: the supervisor's hello carries the term before its grant.
    pub stale_hello: bool,
    /// Planted: the queue's old mode switch (`same-epoch-switch`): the
    /// open does not close the filling epoch, so the re-protected
    /// session's first cut closes it, which the gate oracle must refuse.
    pub same_epoch: bool,
    /// TASK-0093: the standby is not lost but cut off while the witness is
    /// unreachable (see [`witness_return`]).
    pub witness_return: bool,
    /// TASK-0157: the standby's receiver is killed, its links up (see
    /// [`kill_receiver`]): the first loss on an ack, every later one in
    /// the live seed of the node that came back (the cycle before ends
    /// unprotected).
    pub receiver: bool,
}

/// The ack the primary is killed on after the cycles (the journey's K):
/// the client parks after it until the fault, so cycles that take longer
/// than the client's acks only make it wait.
/// The unprotected client runs fast (about 80 acks/s): three cycles at
/// host load ~85 took 172 and 226 acks for the first two, so 400 ran out
/// before the third (TASK-0172).
pub const KILL_ACK: u64 = 800;
/// Acks between a re-protection and the next standby loss: output the
/// re-protected primary held and released on the new standby's acks.
const CYCLE_ACKS: u64 = 10;
/// Bounds going unprotected after a standby loss: `--unprotected-after`
/// plus the claim.
const UNPROTECTED_BOUND: Duration = Duration::from_secs(10);
/// Bounds the re-protection after the node came back: the supervisor's
/// next try plus the seed.
const REPROTECTED_BOUND: Duration = Duration::from_secs(20);

/// One cycle's stamps (CLOCK_REALTIME ns) and the supervisor's own count.
#[derive(Debug, Clone)]
pub struct Cycle {
    pub ack: u64,
    pub kill_t: u64,
    /// The primary was protected at the loss: it must hold its output
    /// until the sole grant. A loss in the seed of a re-protection finds
    /// it unprotected already.
    pub protected_at_kill: bool,
    /// The node started coming back (links restored first).
    pub node_back_t: u64,
    /// The new receiver listens.
    pub listening_t: u64,
    /// The supervisor's `reprotected` line was read, and its
    /// unprotected -> released first cut of the new standby, ms; `None`
    /// when the next loss came in the new standby's seed.
    pub reprotected: Option<(u64, u64)>,
    pub term: u64,
}

/// Run `r.cycles` cycles (see the module doc), the first on ack `first`.
/// `recv` (the standby's node agent) is replaced by each new one;
/// `ram_file` is the standby's guest RAM. With the stale-hello plant one
/// cycle runs and ends after the refusal (checked here).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    rig: &mut Rig,
    out: &Path,
    client: &mut Child,
    sup: &mut Supervisor,
    recv: &mut Supervisor,
    ram_file: &Path,
    r: Reprotect,
    first: u64,
) -> Result<Vec<Cycle>> {
    let mut cycles = Vec::new();
    let mut at = first;
    // The node that came back in the cycle before is being seeded: this
    // cycle's loss is its receiver, killed in the seed.
    let mut in_seed = false;
    // The witness-return cycle waits for the sole grant itself.
    let mut returned = None;
    for i in 1..=r.cycles {
        let (ack, kill_t) = if in_seed {
            (acks_now(out)?, kill_in_seed(rig, out, recv, i)?)
        } else {
            let ack = wait_acks(out, client, at)?;
            let t = if r.witness_return {
                let (t, line) = witness_return(rig, out, sup, ack)?;
                returned = Some(line);
                t
            } else if r.receiver {
                let t = kill_receiver(rig, out, recv, None)?;
                rig.event(|t| bennu_harness::rig_log::RigEvent::Note {
                    t,
                    text: format!("that was on ack {ack} (re-protection cycle {i})"),
                })?;
                t
            } else {
                // Power pulled as kill_node does it, but noted, not a `kill`
                // line: the rig log has one kill per node, the primary's last.
                let t = rig.cut_all(&topo::links_of(STANDBY))?;
                rig.event(|t| bennu_harness::rig_log::RigEvent::Note {
                    t,
                    text: format!("standby power pulled on ack {ack} (re-protection cycle {i})"),
                })?;
                rig.remove_guest(STANDBY)?;
                crate::rig::stop_tree(recv.child()).map_err(|e| format!("standby node: {e}"))?;
                t
            };
            (ack, t)
        };
        let line = match returned.take() {
            Some(l) => l,
            None => sup
                .wait_line("unprotected", UNPROTECTED_BOUND)
                .map_err(|e| format!("cycle {i}: {e}"))?,
        };
        let term: u64 = word_after(&line, "unprotected")?;
        say(&format!(
            "reprotect cycle {i}: standby lost on ack {ack}; {line}"
        ));
        let protected_at_kill = !in_seed;
        let node_back_t = now_ns();
        // TASK-0142: the primary's status, watched from before the node
        // comes back, must read seeding, then protected.
        let phases = watch_phases(out.join(format!("status-{PRIMARY}")));
        if r.witness_return {
            // Its agent started a fresh standby on the resync by itself.
            recv.wait_line("listening", REPROTECTED_BOUND)
                .map_err(|e| format!("cycle {i}: {STANDBY} node: {e}"))?;
        } else {
            *recv = restart_standby(rig, out, !r.receiver)?;
        }
        let listening_t = now_ns();
        if r.stale_hello {
            stale_hello_check(out, recv, ram_file, term)?;
            return Ok(cycles);
        }
        in_seed = r.receiver && i < r.cycles;
        let reprotected = if in_seed {
            None
        } else {
            let line = sup
                .wait_line("reprotected", REPROTECTED_BOUND)
                .map_err(|e| format!("cycle {i}: {e}"))?;
            let seen_t = now_ns();
            let (t, ms) = (
                word_after(&line, "reprotected")?,
                word_after(&line, "unprotected-ms")?,
            );
            ensure(t == term, || {
                format!("cycle {i}: unprotected under {term}, '{line}'")
            })?;
            let seen = phases
                .join()
                .map_err(|_| "status watcher panicked".to_string())?;
            let words: Vec<&str> = seen.iter().map(|(p, _)| p.as_str()).collect();
            ensure(words.ends_with(&["seeding", "protected"]), || {
                format!(
                    "cycle {i}: the primary's status read {words:?} during the rejoin, want seeding then protected"
                )
            })?;
            say(&format!(
                "reprotect cycle {i}: status read {}",
                words.join(" -> ")
            ));
            let status = read(out, &format!("status-{PRIMARY}"))?;
            ensure(crate::status::protected_primary(&status, term), || {
                format!("cycle {i}: status after '{line}':\n{status}")
            })?;
            say(&format!("reprotect cycle {i}: {line}"));
            Some((seen_t, ms))
        };
        cycles.push(Cycle {
            ack,
            kill_t,
            protected_at_kill,
            node_back_t,
            listening_t,
            reprotected,
            term,
        });
        at = acks_now(out)? + CYCLE_ACKS;
    }
    Ok(cycles)
}

/// Bounds the standby node's own end after its receiver was killed.
const NODE_END_BOUND: Duration = Duration::from_secs(10);

/// TASK-0157: SIGKILL the standby's receiver process (by its node log),
/// its links up, so the replication stream ends with a FIN or RST, not
/// silence. With `after_ack` the kill is the run's fault (`kill standby
/// after-ack K`), else a note. The node agent must end by itself (a role
/// process killed is nothing it handles; it stops its QEMU first); the rig
/// then reaps what is left. Returns the kill's stamp.
pub(crate) fn kill_receiver(
    rig: &mut Rig,
    out: &Path,
    recv: &mut Supervisor,
    after_ack: Option<u64>,
) -> Result<u64> {
    use bennu_harness::rig_log::RigEvent;
    let pid = crate::node::last_pid(&crate::nodes::log(out, STANDBY)?, "receiver")
        .ok_or_else(|| format!("node-{STANDBY}.log: no receiver pid"))?;
    let t = match after_ack {
        Some(seq) => rig.event(|t| RigEvent::Kill {
            t,
            node: STANDBY.into(),
            after_ack: Some(seq),
        })?,
        None => rig.event(|t| RigEvent::Note {
            t,
            text: format!("standby receiver {pid} killed, links up"),
        })?,
    };
    crate::rig::signal(pid, "KILL")?;
    let deadline = Instant::now() + NODE_END_BOUND;
    while crate::rig::alive(recv.child().id()) {
        ensure(Instant::now() < deadline, || {
            format!(
                "the {STANDBY} node still runs {NODE_END_BOUND:?} after its receiver was killed"
            )
        })?;
        thread::sleep(POLL);
    }
    rig.remove_guest(STANDBY)?;
    crate::rig::stop_tree(recv.child()).map_err(|e| format!("standby node: {e}"))?;
    if after_ack.is_some() {
        rig.event(|t| RigEvent::Dead {
            t,
            node: STANDBY.into(),
        })?;
    }
    Ok(t)
}

/// TASK-0157: the node that came back is being seeded: once its receiver
/// logged the primary's hello (the seed follows at once: restart, live
/// seed passes), kill it as [`kill_receiver`] does. The supervisor must
/// have seen the loss in the live seed (`standby-lost epoch 0: seed pass`),
/// checked here once it went sole again.
fn kill_in_seed(rig: &mut Rig, out: &Path, recv: &mut Supervisor, i: u32) -> Result<u64> {
    let log = latest_logs(out, STANDBY)?.join("receiver.log");
    let deadline = Instant::now() + REPROTECTED_BOUND;
    while !fs::read_to_string(&log)
        .unwrap_or_default()
        .contains(" hello ")
    {
        ensure(Instant::now() < deadline, || {
            format!(
                "cycle {i}: no hello in {} within {REPROTECTED_BOUND:?}",
                log.display()
            )
        })?;
        thread::sleep(Duration::from_millis(1));
    }
    let lost_before = seed_losses(out)?;
    let t = kill_receiver(rig, out, recv, None)?;
    rig.event(|t| bennu_harness::rig_log::RigEvent::Note {
        t,
        text: format!("that was in its seed (re-protection cycle {i})"),
    })?;
    let deadline = Instant::now() + UNPROTECTED_BOUND;
    while seed_losses(out)? == lost_before {
        ensure(Instant::now() < deadline, || {
            format!(
                "cycle {i}: the receiver was killed after the primary's hello, but the supervisor \
                 logged no loss in the live seed:\n{}",
                read(out, "supervisor.log").unwrap_or_default()
            )
        })?;
        thread::sleep(POLL);
    }
    Ok(t)
}

/// The supervisor's `standby-lost` lines of a live seed.
fn seed_losses(out: &Path) -> Result<usize> {
    Ok(read(out, "supervisor.log")?
        .lines()
        .filter(|l| l.contains(" standby-lost epoch 0: seed pass "))
        .count())
}

/// How long the witness stays unreachable after the replication cut in a
/// witness-return cycle: the standby detects and fails to claim, the
/// primary fails to go sole and holds.
const WITNESS_DOWN: Duration = Duration::from_millis(1500);
/// Between restoring the primary's witness link and the standby's: the
/// witness hears the primary's heartbeats again before any claim of the
/// standby reaches it (else it would rightly fail the primary over).
const WITNESS_HEARS_FIRST: Duration = Duration::from_millis(200);

/// TASK-0093 AC 1, one cycle on ack `ack`: both witness links cut, then
/// the replication link (heartbeats and stream). The standby detects and
/// cannot claim; the primary cannot go sole and holds. After
/// [`WITNESS_DOWN`] the witness comes back (the primary's link first): the
/// primary's next sole claim is granted and it serves on; the standby's
/// claims are refused (holder heard, then stale-term) and its receiver
/// ends with exit 3, resync needed: its node agent starts a fresh
/// standby, which the replication link, restored now, lets the primary
/// seed. Returns the cut's stamp and the supervisor's `unprotected` line.
fn witness_return(
    rig: &mut Rig,
    out: &Path,
    sup: &mut Supervisor,
    ack: u64,
) -> Result<(u64, String)> {
    rig.cut_all(&["primary-wit".to_string(), "standby-wit".to_string()])?;
    let cut_t = rig.cut_all(&["primary-repl".to_string()])?;
    rig.event(|t| bennu_harness::rig_log::RigEvent::Note {
        t,
        text: format!("witness unreachable, then replication cut on ack {ack}"),
    })?;
    crate::poc::wait_receiver_line(out, "claim-failed", UNPROTECTED_BOUND)?;
    thread::sleep(WITNESS_DOWN);
    ensure(
        !read(out, "supervisor.log")?.contains(" unprotected term "),
        || "the primary went sole while the witness was unreachable".into(),
    )?;
    rig.restore("primary-wit")?;
    thread::sleep(WITNESS_HEARS_FIRST);
    rig.restore("standby-wit")?;
    let line = sup.wait_line("unprotected", UNPROTECTED_BOUND)?;
    let ended = crate::fence::wait_resync(out, UNPROTECTED_BOUND)?;
    let log = read_receiver_log(out)?;
    ensure(
        ended.contains(&format!("exit status: {}", crate::receiver::RESYNC_EXIT))
            && log.contains(crate::receiver::RESYNC)
            && !log.contains(" granted ")
            && !log.contains(" self-promoted "),
        || {
            format!(
                "the cut-off standby: '{ended}', want exit {} ({}), never granted:
{log}",
                crate::receiver::RESYNC_EXIT,
                crate::receiver::RESYNC
            )
        },
    )?;
    say(&format!(
        "witness back: {line}; the cut-off standby's {ended}"
    ));
    rig.restore("primary-repl")?;
    Ok((cut_t, line))
}

/// The client's acks so far.
fn acks_now(out: &Path) -> Result<u64> {
    let text = match fs::read_to_string(out.join("client.log")) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("client.log: {e}")),
    };
    Ok(crate::trigger::scan(&text).acks.len() as u64)
}

/// Wait until the client has `n` acks; the sequence number of the n-th.
/// The client parks at [`KILL_ACK`], so `n` past it is an error.
fn wait_acks(out: &Path, client: &mut Child, n: u64) -> Result<u64> {
    ensure(n < KILL_ACK, || {
        format!("a cycle would start on ack {n}, at or past the kill on ack {KILL_ACK}")
    })?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let text = fs::read_to_string(out.join("client.log")).unwrap_or_default();
        let p = crate::trigger::scan(&text);
        if let Some(a) = p.acks.get(n as usize - 1) {
            return Ok(a.seq);
        }
        if let Some(end) = p.end {
            return Err(format!(
                "client ended '{end}' after {} acks, before ack {n}",
                p.acks.len()
            ));
        }
        if client.try_wait().map_err(|e| e.to_string())?.is_some() || Instant::now() > deadline {
            return Err(format!("no ack {n}: {} acks", p.acks.len()));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// The value after `key` in a space-separated line.
fn word_after(line: &str, key: &str) -> Result<u64> {
    let mut w = line.split(' ');
    w.by_ref().find(|&k| k == key);
    w.next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("no number after '{key}' in '{line}'"))
}

/// The standby node boots again: its links restored if `cut`, its agent started
/// from its config (it takes the current term from the witness's lease
/// and comes up as a fresh standby, logging into the first unused
/// `standby-<k>/`). Returns the agent once its receiver listens.
pub(crate) fn restart_standby(rig: &mut Rig, out: &Path, cut: bool) -> Result<Supervisor> {
    if cut {
        for l in topo::links_of(STANDBY) {
            rig.restore(&l)?;
        }
    }
    let mut node = crate::nodes::start(rig, out, STANDBY)?;
    node.wait_line("listening", REPROTECTED_BOUND)
        .map_err(|e| format!("{STANDBY} node: {e}"))?;
    Ok(node)
}

/// Bounds [`watch_phases`].
const PHASE_WATCH: Duration = Duration::from_secs(30);

/// On a thread: the phases the status file at `path` reads, each change
/// with its stamp, polled every millisecond until it reads protected
/// after seeding (or [`PHASE_WATCH`] passed).
fn watch_phases(path: PathBuf) -> thread::JoinHandle<Vec<(String, u64)>> {
    thread::spawn(move || {
        let deadline = Instant::now() + PHASE_WATCH;
        let mut seen: Vec<(String, u64)> = Vec::new();
        while Instant::now() < deadline {
            if let Some(p) = fs::read_to_string(&path)
                .ok()
                .and_then(|t| crate::status::phase(&t))
                && seen.last().is_none_or(|(q, _)| *q != p)
            {
                let done = p == "protected" && seen.iter().any(|(q, _)| q == "seeding");
                seen.push((p, now_ns()));
                if done {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
        seen
    })
}

/// The receiver log of `node`'s newest role, by its node log.
pub(crate) fn latest_logs(out: &Path, node: &str) -> Result<PathBuf> {
    crate::node::roles(&crate::nodes::log(out, node)?)
        .pop()
        .map(|(_, _, _, d)| d)
        .ok_or_else(|| format!("node-{node}.log: no role yet"))
}

/// The planted stale hello: the new standby, at `term` from the lease,
/// refused the hello of `term - 1` naming both terms, and its receiver
/// (and so its node agent) ended non-zero; its RAM file is still all zero.
fn stale_hello_check(out: &Path, recv: &mut Supervisor, ram: &Path, term: u64) -> Result<()> {
    let deadline = Instant::now() + REPROTECTED_BOUND;
    let st = loop {
        if let Some(st) = recv.child().try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        ensure(Instant::now() < deadline, || {
            "the standby did not end on the stale hello".into()
        })?;
        thread::sleep(POLL);
    };
    let log = fs::read_to_string(latest_logs(out, STANDBY)?.join("receiver.log"))
        .map_err(|e| format!("the new standby's receiver.log: {e}"))?;
    let want = format!(
        "hello-refused stale-term sender {}, receiver {term}",
        term - 1
    );
    let mut zero = true;
    let mut f = fs::File::open(ram).map_err(|e| format!("{}: {e}", ram.display()))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("{}: {e}", ram.display()))?;
        if n == 0 {
            break;
        }
        zero &= buf[..n].iter().all(|&b| b == 0);
    }
    ensure(log.contains(&want) && !st.success() && zero, || {
        format!(
            "stale hello: want '{want}' in receiver.log, a non-zero exit and an untouched RAM \
             file; exit {st}, RAM all zero {zero}:\n{log}"
        )
    })?;
    say(&format!(
        "planted stale hello: the new standby (term {term}) refused it: {want}; node {st}; RAM file untouched"
    ));
    Ok(())
}

/// After the run: per cycle, no guest frame of the primary from the
/// standby's kill plus `grace` until the witness's `sole` note of its
/// term (output only on the grant); writes `reprotect` with the timing
/// table. `witness.log` holds the sole notes.
pub fn report(out: &Path, seen: &[Seen], cycles: &[Cycle], grace: Duration) -> Result<()> {
    let grace = u64::try_from(grace.as_nanos()).map_err(|e| e.to_string())?;
    let wlog = read(out, "witness.log")?;
    let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 / 1e6;
    let mut text = String::from(
        "bennu-reprotect 1\n# cycle ack term kill->unprotected-ms node-back->listening-ms \
         listening->reprotected-ms kill->reprotected-ms supervisor-unprotected-ms\n",
    );
    for (i, c) in cycles.iter().enumerate() {
        let sole_t = wlog
            .lines()
            .find_map(|l| {
                let w: Vec<&str> = l.split(' ').collect();
                match w[..] {
                    [t, "sole", node, "term", term]
                        if node == PRIMARY && term == c.term.to_string() =>
                    {
                        t.parse().ok()
                    }
                    _ => None,
                }
            })
            .ok_or_else(|| {
                format!(
                    "cycle {}: no 'sole {PRIMARY} term {}' in witness.log",
                    i + 1,
                    c.term
                )
            })?;
        // A loss in a re-protection's seed finds the primary unprotected.
        let early = seen
            .iter()
            .filter(|s| c.protected_at_kill && s.node == PRIMARY && s.headers.src_mac == GUEST_MAC)
            .filter(|s| s.t >= c.kill_t + grace && s.t < sole_t)
            .count();
        ensure(early == 0, || {
            format!(
                "cycle {}: {early} guest frame(s) of {PRIMARY} after the standby's kill and before the sole grant",
                i + 1
            )
        })?;
        let (back, total, sup_ms) = match c.reprotected {
            Some((seen_t, sup_ms)) => (
                format!("{:.1}", ms(c.listening_t, seen_t)),
                format!("{:.1}", ms(c.kill_t, seen_t)),
                sup_ms.to_string(),
            ),
            None => ("-".into(), "-".into(), "-".into()),
        };
        text.push_str(&format!(
            "cycle {} {} {} {:.1} {:.1} {back} {total} {sup_ms}\n",
            i + 1,
            c.ack,
            c.term,
            ms(c.kill_t, sole_t),
            ms(c.node_back_t, c.listening_t),
        ));
    }
    write_new(&out.join("reprotect"), &text)?;
    say(&format!("reprotect:\n{text}"));
    Ok(())
}
