//! Re-protection driven by the nodes (TASK-0138, TASK-0093, TASK-0143):
//! the cycles of a `reprotect-*` fence journey (`fence.rs`, [`Reprotect`]).
//!
//! A cycle: on an ack, the standby's power is pulled (links cut, QEMU and
//! receiver killed: the rig's fault). The primary holds until its batch
//! waited `--unprotected-after`, is granted the next term as sole holder
//! and serves on (`unprotected <T>`). Then the standby node comes back as
//! a node would boot: its links up, a fresh resident QEMU on an all-zero
//! RAM file, a receiver that takes its term from the witness's lease
//! (`--term lease`). Nothing tells the primary: its supervisor tries the
//! standby's address every `--reprotect-ms` (default 1 s), says the hello
//! of its term, and on the answer seeds the new standby (`x-bennu-restart`,
//! a live seed if configured, the first cut at parent 0) and holds its
//! output again (`reprotected <T> ...`). No rig promotion: a later failover
//! is the standby's detector and the witness's grant, judged by the
//! checker.
//!
//! Planted (`stale-hello`): the supervisor says the hello of the term
//! before its sole grant, as an old primary that lost the lease would.
//! The new standby must refuse it naming both terms and end before it
//! writes anything (TASK-0143 AC 1).

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use bennu_harness::text::now_ns;

use crate::capture::Seen;
use crate::poc::{ANNOUNCE_OFF, POLL, Supervisor, read, start_receiver};
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{ensure, say};
use crate::topology::{self as topo, GUEST_IP, GUEST_MAC, PRIMARY, STANDBY};

/// What a `reprotect-*` journey does besides the fence journey's case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reprotect {
    /// Standby losses, each followed by its node coming back.
    pub cycles: u32,
    /// Planted: the supervisor's hello carries the term before its grant.
    pub stale_hello: bool,
    /// TASK-0093: the standby is not lost but cut off while the witness is
    /// unreachable (see [`witness_return`]).
    pub witness_return: bool,
}

/// The ack the primary is killed on after the cycles (the journey's K):
/// the client parks after it until the fault, so cycles that take longer
/// than the client's acks only make it wait.
pub const KILL_ACK: u64 = 400;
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
    /// The node started coming back (links restored first).
    pub node_back_t: u64,
    /// The new receiver listens.
    pub listening_t: u64,
    /// The supervisor's `reprotected` line was read.
    pub reprotected_seen_t: u64,
    pub term: u64,
    /// The supervisor's unprotected -> released first cut of the new
    /// standby, ms.
    pub unprotected_ms: u64,
}

/// The standby node's parts a cycle replaces.
pub struct StandbyNode<'a> {
    pub ram_dir: &'a Path,
    pub ram_file: &'a Path,
    pub knobs: crate::qemu::Knobs,
    /// The receiver's arguments, `--term` as given: [`restart_standby`]
    /// asks the lease instead.
    pub args: &'a [&'a str],
}

/// Run `r.cycles` cycles (see the module doc), the first on ack `first`.
/// `recv` is replaced by each new receiver. With the stale-hello plant one
/// cycle runs and ends after the refusal (checked here).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    rig: &mut Rig,
    out: &Path,
    client: &mut Child,
    sup: &mut Supervisor,
    recv: &mut Child,
    node: &StandbyNode,
    r: Reprotect,
    first: u64,
) -> Result<Vec<Cycle>> {
    let mut cycles = Vec::new();
    let mut at = first;
    for i in 1..=r.cycles {
        let ack = wait_acks(out, client, at)?;
        let (kill_t, line) = if r.witness_return {
            witness_return(rig, out, sup, recv, ack)?
        } else {
            // Power pulled as kill_node does it, but noted, not a `kill`
            // line: the rig log has one kill per node, the primary's last.
            let t = rig.cut_all(&topo::links_of(STANDBY))?;
            rig.event(|t| bennu_harness::rig_log::RigEvent::Note {
                t,
                text: format!("standby power pulled on ack {ack} (re-protection cycle {i})"),
            })?;
            rig.remove_guest(STANDBY)?;
            recv.kill()
                .and_then(|()| recv.wait().map(drop))
                .map_err(|e| format!("kill receiver: {e}"))?;
            let line = sup
                .wait_line("unprotected", UNPROTECTED_BOUND)
                .map_err(|e| format!("cycle {i}: {e}"))?;
            (t, line)
        };
        let term: u64 = word_after(&line, "unprotected")?;
        say(&format!("reprotect cycle {i}: standby killed on ack {ack}; {line}"));
        let node_back_t = now_ns();
        *recv = restart_standby(rig, out, i, node, !r.witness_return)?;
        let listening_t = now_ns();
        if r.stale_hello {
            stale_hello_check(out, recv, node.ram_file, term)?;
            return Ok(cycles);
        }
        let line = sup
            .wait_line("reprotected", REPROTECTED_BOUND)
            .map_err(|e| format!("cycle {i}: {e}"))?;
        let reprotected_seen_t = now_ns();
        let (t, ms) = (word_after(&line, "reprotected")?, word_after(&line, "unprotected-ms")?);
        ensure(t == term, || format!("cycle {i}: unprotected under {term}, '{line}'"))?;
        let status = read(out, "status")?;
        ensure(
            status == format!("role primary\nterm {term}\nprotected yes\n"),
            || format!("cycle {i}: status after '{line}':\n{status}"),
        )?;
        say(&format!("reprotect cycle {i}: {line}"));
        cycles.push(Cycle {
            ack,
            kill_t,
            node_back_t,
            listening_t,
            reprotected_seen_t,
            term,
            unprotected_ms: ms,
        });
        at = acks_now(out)? + CYCLE_ACKS;
    }
    Ok(cycles)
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
/// claims are refused (holder heard, then stale-term) and it ends with
/// exit 3, resync needed. Then the replication link returns and the node
/// starts a fresh standby, as for a lost one. Returns the cut's stamp and
/// the supervisor's `unprotected` line.
fn witness_return(
    rig: &mut Rig,
    out: &Path,
    sup: &mut Supervisor,
    recv: &mut Child,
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
    let deadline = Instant::now() + UNPROTECTED_BOUND;
    let st = loop {
        if let Some(st) = recv.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        ensure(Instant::now() < deadline, || "the cut-off standby did not end after the sole grant".into())?;
        thread::sleep(POLL);
    };
    let log = read(out, "receiver.log")?;
    ensure(
        st.code() == Some(crate::receiver::RESYNC_EXIT.into())
            && log.contains(crate::receiver::RESYNC)
            && !log.contains(" granted ")
            && !log.contains(" self-promoted "),
        || format!("the cut-off standby: exit {st}, want {} ({}), never granted:
{log}", crate::receiver::RESYNC_EXIT, crate::receiver::RESYNC),
    )?;
    say(&format!("witness back: {line}; the cut-off standby ended {st} ({})", crate::receiver::RESYNC));
    rig.restore("primary-repl")?;
    rig.remove_guest(STANDBY)?;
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
            return Err(format!("client ended '{end}' after {} acks, before ack {n}", p.acks.len()));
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

/// The standby node boots again (cycle `i`): its links restored if down, the old
/// receiver's logs moved to `standby-<i>/`, a fresh all-zero RAM file, a
/// resident QEMU on it and a receiver of a fresh store that takes its term
/// from the witness's lease. Returns that receiver once it listens.
pub(crate) fn restart_standby(
    rig: &mut Rig,
    out: &Path,
    i: u32,
    node: &StandbyNode,
    links_down: bool,
) -> Result<Child> {
    if links_down {
        for l in topo::links_of(STANDBY) {
            rig.restore(&l)?;
        }
    }
    let old = out.join(format!("standby-{i}"));
    fs::create_dir(&old).map_err(|e| format!("{}: {e}", old.display()))?;
    for f in ["receiver.log", "receiver.stderr"] {
        fs::rename(out.join(f), old.join(f)).map_err(|e| format!("{f}: {e}"))?;
    }
    fs::File::create(node.ram_file)
        .and_then(|f| f.set_len(node.knobs.machine.ram_bytes()))
        .map_err(|e| format!("{}: {e}", node.ram_file.display()))?;
    rig.restart_incoming(STANDBY, GUEST_IP, GUEST_MAC, node.knobs, node.ram_file)?;
    rig.qmp(STANDBY, crate::supervisor::X_IGNORE_SHARED)?;
    rig.qmp(STANDBY, ANNOUNCE_OFF)?;
    let store: PathBuf = node.ram_dir.join(format!("store-{}", i + 1));
    fs::create_dir(&store).map_err(|e| format!("{}: {e}", store.display()))?;
    let mut args: Vec<&str> = node.args.to_vec();
    let at = args
        .iter()
        .position(|a| *a == "--term")
        .ok_or("the standby's arguments have no --term")?;
    args[at + 1] = "lease";
    start_receiver(rig, out, &store, Some(node.ram_file), &args)
}

/// The planted stale hello: the new standby, at `term` from the lease,
/// refused the hello of `term - 1` naming both terms and ended non-zero;
/// its RAM file is still all zero.
fn stale_hello_check(out: &Path, recv: &mut Child, ram: &Path, term: u64) -> Result<()> {
    let deadline = Instant::now() + REPROTECTED_BOUND;
    let st = loop {
        if let Some(st) = recv.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        ensure(Instant::now() < deadline, || "the standby did not end on the stale hello".into())?;
        thread::sleep(POLL);
    };
    let log = read(out, "receiver.log")?;
    let want = format!("hello-refused stale-term sender {}, receiver {term}", term - 1);
    let mut zero = true;
    let mut f = fs::File::open(ram).map_err(|e| format!("{}: {e}", ram.display()))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", ram.display()))?;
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
    say(&format!("planted stale hello: the new standby (term {term}) refused it: {want}; exit {st}; RAM file untouched"));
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
                    [t, "sole", node, "term", term] if node == PRIMARY && term == c.term.to_string() => {
                        t.parse().ok()
                    }
                    _ => None,
                }
            })
            .ok_or_else(|| format!("cycle {}: no 'sole {PRIMARY} term {}' in witness.log", i + 1, c.term))?;
        let early = seen
            .iter()
            .filter(|s| s.node == PRIMARY && s.headers.src_mac == GUEST_MAC)
            .filter(|s| s.t >= c.kill_t + grace && s.t < sole_t)
            .count();
        ensure(early == 0, || {
            format!("cycle {}: {early} guest frame(s) of {PRIMARY} after the standby's kill and before the sole grant", i + 1)
        })?;
        text.push_str(&format!(
            "cycle {} {} {} {:.1} {:.1} {:.1} {:.1} {}\n",
            i + 1,
            c.ack,
            c.term,
            ms(c.kill_t, sole_t),
            ms(c.node_back_t, c.listening_t),
            ms(c.listening_t, c.reprotected_seen_t),
            ms(c.kill_t, c.reprotected_seen_t),
            c.unprotected_ms
        ));
    }
    write_new(&out.join("reprotect"), &text)?;
    say(&format!("reprotect:\n{text}"));
    Ok(())
}
