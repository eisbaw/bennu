//! `bennu-rig selftest`: every rig check, run from outside the holder,
//! since some of them kill holders and inspect what is left on the host.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::rig::Result;

fn exe() -> Result<PathBuf> {
    std::env::current_exe().map_err(|e| format!("current_exe: {e}"))
}

/// Start `bennu-rig scenario <name>` (its own holder), output to
/// `<out>/<label>.log`, artifacts in `<out>/<label>/`.
fn start_scenario(out: &Path, name: &str, label: &str, seed: u64) -> Result<(Child, PathBuf)> {
    let dir = out.join(label);
    let log = out.join(format!("{label}.log"));
    let f = File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let f2 = f
        .try_clone()
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let child = Command::new(exe()?)
        .args(["scenario", name, "--out"])
        .arg(&dir)
        .args(["--seed", &seed.to_string()])
        .stdin(Stdio::null())
        .stdout(f)
        .stderr(f2)
        .spawn()
        .map_err(|e| format!("spawn scenario {name}: {e}"))?;
    Ok((child, dir))
}

fn finish_scenario(mut child: Child, out: &Path, label: &str) -> Result<()> {
    let st = child.wait().map_err(|e| format!("{label}: wait: {e}"))?;
    let log = fs::read_to_string(out.join(format!("{label}.log"))).unwrap_or_default();
    if st.success() {
        eprint!("{log}");
        Ok(())
    } else {
        Err(format!("{label} {st}:\n{log}"))
    }
}

fn scenario(out: &Path, name: &str, seed: u64) -> Result<()> {
    let (c, _) = start_scenario(out, name, name, seed)?;
    finish_scenario(c, out, name)
}

/// AC: two rig runs at once both work (same names and addresses inside).
fn concurrent(out: &Path) -> Result<()> {
    let (a, _) = start_scenario(out, "links", "links-a", 0)?;
    let (b, _) = start_scenario(out, "links", "links-b", 0)?;
    let ra = finish_scenario(a, out, "links-a");
    let rb = finish_scenario(b, out, "links-b");
    ra.and(rb)
}

/// AC: the rig fails loudly without KVM. /dev/kvm is replaced by /dev/null
/// in a private mount namespace; preflight must refuse it.
fn no_kvm() -> Result<()> {
    let out = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount", "--", "sh", "-c"])
        .arg(r#"mount --bind /dev/null /dev/kvm && exec "$0" preflight"#)
        .arg(exe()?)
        .output()
        .map_err(|e| format!("unshare: {e}"))?;
    expect_refusal(&out, "is not the KVM device")
}

/// AC: the rig fails loudly without user namespaces: preflight run where
/// the kernel refuses another one (nesting depth exhausted).
fn no_userns() -> Result<()> {
    let exe = exe()?;
    let out = Command::new(&exe)
        .arg("__exhaust-userns")
        .arg(&exe)
        .arg("preflight")
        .output()
        .map_err(|e| format!("__exhaust-userns: {e}"))?;
    expect_refusal(&out, "user namespaces unavailable")
}

fn expect_refusal(out: &std::process::Output, want: &str) -> Result<()> {
    let err = String::from_utf8_lossy(&out.stderr);
    if out.status.success() || !err.contains(want) {
        return Err(format!(
            "want a failure naming '{want}', got {}: {err}",
            out.status
        ));
    }
    eprintln!("bennu-rig: refused as expected: {}", err.trim());
    Ok(())
}

/// Every journey scenario of the selftest: each is re-judged by
/// [`replay_journeys`].
const JOURNEYS: [&str; 26] = [
    "unprotected",
    "unprotected-noop-kill",
    "migration",
    "migration-no-announce",
    "poc-c",
    "poc-c-early-release",
    "poc-d-output",
    "poc-d-output-blind-trigger",
    "poc-d-output-bg-quiet",
    "crash-after-commit",
    "fence-promote-without-grant",
    "poc-c-production",
    "fence-partition",
    "fence-grant-before-fence",
    "fence-delayed-ack",
    "fence-delayed-ack-no-fence",
    "fence-receiver-killed",
    "fence-standby-killed-unprotected",
    "reprotect-cycles",
    "fence-witness-unreachable",
    "weather-data-down-kill",
    "fence-freeze-qemu",
    "partition-qemu-dies",
    "fence-self-check",
    "pocj-isolate",
    "pocj-early-reemit",
];

/// AC: a run is re-judged from its artifact directory alone:
/// `bennu-harness replay` re-reads each journey directory after the run
/// finished and must reproduce the recorded verdict byte for byte (so no
/// evidence was written after judging, and judging is deterministic).
/// Location independence is `tests/replay.rs`'s job.
fn replay_journeys(out: &Path) -> Result<()> {
    let harness = exe()?.with_file_name("bennu-harness");
    for name in JOURNEYS {
        let dir = out.join(name);
        let r = Command::new(&harness)
            .args(["replay", "--run"])
            .arg(&dir)
            .output()
            .map_err(|e| format!("{}: {e}", harness.display()))?;
        let text = String::from_utf8_lossy(&r.stdout);
        if r.status.code() != Some(0) || !text.starts_with("replay reproduced ") {
            return Err(format!(
                "{name}: replay exit {:?}:\n{text}{}",
                r.status.code(),
                String::from_utf8_lossy(&r.stderr)
            ));
        }
        let verdict = text
            .lines()
            .find(|l| l.starts_with("verdict "))
            .unwrap_or("no verdict line");
        eprintln!("bennu-rig: replay of {name}: {verdict} reproduced");
    }
    Ok(())
}

/// The pinned machine starts under KVM with $QEMU_BIN, before any VM run.
fn kvm_smoke() -> Result<()> {
    let bin = crate::vm::qemu_bin()?;
    crate::vm::smoke(&bin).map(drop)
}

/// One process as /proc shows it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Proc {
    pid: u32,
    ppid: u32,
    /// Start time in clock ticks: tells a reused PID from the original.
    start: u64,
    comm: String,
}

/// A process from /proc/<pid>/stat.
fn stat(pid: u32) -> Option<Proc> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm may contain spaces and parentheses: split at the last ')'.
    let (head, rest) = s.rsplit_once(')')?;
    let comm = head.split_once('(')?.1.to_string();
    let f: Vec<&str> = rest.split_whitespace().collect();
    // rest starts at field 3 (state); ppid is field 4, starttime field 22.
    let ppid = f.get(1)?.parse().ok()?;
    let start = f.get(19)?.parse().ok()?;
    Some(Proc {
        pid,
        ppid,
        start,
        comm,
    })
}

fn all_pids() -> Vec<u32> {
    fs::read_dir("/proc")
        .map(|d| {
            d.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// `root` and all its descendants.
fn tree(root: u32) -> Vec<Proc> {
    let mut children: BTreeMap<u32, Vec<Proc>> = BTreeMap::new();
    let mut by_pid = BTreeMap::new();
    for pid in all_pids() {
        if let Some(p) = stat(pid) {
            children.entry(p.ppid).or_default().push(p.clone());
            by_pid.insert(pid, p);
        }
    }
    let mut out: Vec<Proc> = by_pid.get(&root).cloned().into_iter().collect();
    let mut i = 0;
    while i < out.len() {
        out.extend(children.get(&out[i].pid).cloned().unwrap_or_default());
        i += 1;
    }
    out
}

fn netns(pid: u32) -> Option<String> {
    fs::read_link(format!("/proc/{pid}/ns/net"))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Whatever of `procs` and `namespaces` still exists on the host.
fn leftovers(procs: &[Proc], namespaces: &BTreeSet<String>) -> Vec<String> {
    let mut left = Vec::new();
    for p in procs {
        if stat(p.pid).is_some_and(|q| q.start == p.start) {
            left.push(format!("process {} ({})", p.pid, p.comm));
        }
    }
    // A namespace lives while a process is in it or an nsfs mount names it.
    for pid in all_pids() {
        if let Some(ns) = netns(pid).filter(|ns| namespaces.contains(ns)) {
            left.push(format!("{ns} held by pid {pid}"));
        }
    }
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    for ns in namespaces {
        if mounts.contains(ns.as_str()) {
            left.push(format!("{ns} bind-mounted"));
        }
    }
    left
}

#[derive(Debug, Clone, Copy)]
enum Victim {
    /// The process the caller started (`unshare`, the holder).
    Holder,
    /// PID 1 inside the holder (the scenario driver).
    Driver,
}

/// AC: killing the holder mid-run leaves no namespaces, links or
/// processes. Links live in the rig's network namespaces, so "no
/// namespace left" covers them.
fn teardown(out: &Path, victim: Victim) -> Result<()> {
    let label = format!("hold-{victim:?}").to_lowercase();
    let (mut child, dir) = start_scenario(out, "hold", &label, 0)?;
    let r = kill_and_check(&mut child, &dir, out, &label, victim);
    if r.is_err() {
        // Never leave the holder running; a no-op if it is already reaped.
        let _ = child.kill();
        let _ = child.wait();
    }
    r
}

fn kill_and_check(
    child: &mut Child,
    dir: &Path,
    out: &Path,
    label: &str,
    victim: Victim,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dir.join("ready").exists() {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            let log = fs::read_to_string(out.join(format!("{label}.log"))).unwrap_or_default();
            return Err(format!("hold scenario exited {st} before ready:\n{log}"));
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            return Err("hold scenario not ready within 60 s".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    let procs = tree(child.id());
    let ours = netns(std::process::id()).unwrap_or_default();
    let namespaces: BTreeSet<String> = procs
        .iter()
        .filter_map(|p| netns(p.pid))
        .filter(|ns| *ns != ours)
        .collect();
    // Holder's own + switch, client, primary, standby, witness + 2 guests.
    // Fewer means the listing is broken, and an empty listing would pass.
    const MIN_NAMESPACES: usize = 8;
    if namespaces.len() < MIN_NAMESPACES {
        let _ = child.kill();
        return Err(format!(
            "listing found {} rig namespaces in {} processes, expected >= {MIN_NAMESPACES}",
            namespaces.len(),
            procs.len()
        ));
    }
    match victim {
        Victim::Holder => child.kill().map_err(|e| format!("kill holder: {e}"))?,
        Victim::Driver => {
            let driver = procs
                .iter()
                .find(|p| p.ppid == child.id())
                .ok_or("no scenario driver under the holder")?;
            let st = Command::new("kill")
                .args(["-KILL", &driver.pid.to_string()])
                .status()
                .map_err(|e| format!("kill: {e}"))?;
            if !st.success() {
                return Err(format!("kill -KILL {}: {st}", driver.pid));
            }
        }
    }
    child.wait().map_err(|e| format!("wait holder: {e}"))?;
    // The kernel frees namespaces asynchronously; allow it a moment.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = leftovers(&procs, &namespaces);
        if left.is_empty() {
            eprintln!(
                "bennu-rig: teardown ({victim:?} killed): {} processes and {} network namespaces gone",
                procs.len(),
                namespaces.len()
            );
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!(
                "left behind after killing the {victim:?}:\n  {}",
                left.join("\n  ")
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Untimed steps run at a time by default: each scenario is two single-vCPU
/// guests and a few rig processes.
pub const JOBS: usize = 4;

type Step<'a> = (&'static str, Box<dyn Fn() -> Result<()> + Sync + 'a>);

/// Run one step and report it; its name if it failed.
fn run_step((name, step): &Step) -> Option<&'static str> {
    let t0 = Instant::now();
    match step() {
        Ok(()) => {
            eprintln!(
                "bennu-rig: ok   {name} ({:.1} s)",
                t0.elapsed().as_secs_f64()
            );
            None
        }
        Err(e) => {
            eprintln!("bennu-rig: FAIL {name}: {e}");
            Some(name)
        }
    }
}

/// Run `steps` on `jobs` threads, each taking the next unstarted step;
/// the names of those that failed, in list order.
fn run_pool(steps: &[Step], jobs: usize) -> Vec<&'static str> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(Vec::new());
    thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            s.spawn(|| {
                while let Some(step) = steps.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(name) = run_step(step) {
                        failed.lock().unwrap_or_else(|p| p.into_inner()).push(name);
                    }
                }
            });
        }
    });
    let mut failed = failed.into_inner().unwrap_or_else(|p| p.into_inner());
    failed.sort_by_key(|f| steps.iter().position(|(n, _)| n == f));
    failed
}

/// Run every check; report each, fail if any failed. Every scenario has its
/// own holder and namespaces, so the independent steps run `jobs` at a time;
/// the timed ones then run one at a time, and the replay, which reads the
/// journeys' directories, last.
pub fn selftest(out: &Path, seed: u64, jobs: usize) -> Result<()> {
    crate::rig::create_out_dir(out)?;
    let first: Vec<Step> = vec![
        ("preflight", Box::new(crate::holder::preflight)),
        ("KVM smoke", Box::new(kvm_smoke)),
    ];
    let steps: Vec<Step> = vec![
        ("fails loudly without KVM", Box::new(no_kvm)),
        ("fails loudly without user namespaces", Box::new(no_userns)),
        ("two concurrent runs", Box::new(|| concurrent(out))),
        ("moved endpoint", Box::new(|| scenario(out, "move", seed))),
        (
            "capture attribution",
            Box::new(|| scenario(out, "capture", seed)),
        ),
        ("guest VM", Box::new(|| scenario(out, "guest", seed))),
        (
            "unprotected journey",
            Box::new(|| scenario(out, "unprotected", seed)),
        ),
        (
            "unprotected journey, planted no-op kill",
            Box::new(|| scenario(out, "unprotected-noop-kill", seed)),
        ),
        (
            "migration journey (positive control)",
            Box::new(|| scenario(out, "migration", seed)),
        ),
        (
            "migration journey, planted announce off",
            Box::new(|| scenario(out, "migration-no-announce", seed)),
        ),
        (
            "migration journey, planted resumed source (single-emitter check)",
            Box::new(|| scenario(out, "migration-source-resumed", seed)),
        ),
        (
            "output gate: sch_plug holds, limit, second block",
            Box::new(|| scenario(out, "gate-kernel", seed)),
        ),
        (
            "output gate on a KVM guest (gate oracle)",
            Box::new(|| scenario(out, "gate", seed)),
        ),
        (
            "output gate, planted release before ack",
            Box::new(|| scenario(out, "gate-early-release", seed)),
        ),
        (
            "PoC-C: x-bennu-cut in the fork, cross-checked (checker and gate oracle)",
            Box::new(|| scenario(out, "poc-c", seed)),
        ),
        (
            "PoC-C, planted release before the standby applied the batch",
            Box::new(|| scenario(out, "poc-c-early-release", seed)),
        ),
        (
            "PoC-C full-state oracle: standby equals primary at the cut",
            Box::new(|| scenario(out, "poc-c-oracle", seed)),
        ),
        (
            "live seed: two passes while the guest writes, then the first cut: standby equals primary at it",
            Box::new(|| scenario(out, "poc-c-live-seed-oracle", seed)),
        ),
        (
            "live seed, planted last pass never sent: the oracle finds only that pass's pages",
            Box::new(|| scenario(out, "poc-c-live-seed-skip-pass", seed)),
        ),
        (
            "re-seed: a new standby and supervisor on a primary that already cut: standby equals primary at the first cut",
            Box::new(|| scenario(out, "poc-c-reseed-oracle", seed)),
        ),
        (
            "re-seed, planted without x-bennu-restart: the oracle finds pages the new standby never got",
            Box::new(|| scenario(out, "poc-c-reseed-no-restart", seed)),
        ),
        (
            "PoC-C, planted dirty bit cleared before the copy (cross-check and oracle)",
            Box::new(|| scenario(out, "poc-c-clear-dirty-bit", seed)),
        ),
        (
            "PoC-C, cut failed after the bitmap was cleared: dirty bits kept, retried (oracle, gate)",
            Box::new(|| scenario(out, "poc-c-fail-after-clear", seed)),
        ),
        (
            "PoC-C, stock migrate refused while tracking; later writes still shipped (oracle, gate)",
            Box::new(|| scenario(out, "poc-c-migrate-refused", seed)),
        ),
        (
            "PoC-C, protected guest reboots (blocks shipped again), failover; the promoted guest reboots from the shipped ROMs",
            Box::new(|| scenario(out, "poc-c-reboot-protected", seed)),
        ),
        (
            "PoC-C, planted device field changed before the seal (device-state compare at promotion)",
            Box::new(|| scenario(out, "poc-c-dev-field", seed)),
        ),
        (
            "PoC-C, planted BIOS byte not loaded on the standby (ROM oracle)",
            Box::new(|| scenario(out, "poc-c-drop-rom-byte", seed)),
        ),
        (
            "PoC-D: cut only on output waiting at the gate (checker and gate oracle)",
            Box::new(|| scenario(out, "poc-d-output", seed)),
        ),
        (
            "PoC-D, planted output trigger blind to the gate: stalled epoch reported",
            Box::new(|| scenario(out, "poc-d-output-blind-trigger", seed)),
        ),
        (
            "PoC-D, output-bg: a background batch cut while the guest is quiet is promoted",
            Box::new(|| scenario(out, "poc-d-output-bg-quiet", seed)),
        ),
        (
            "PoC-D, output-bg, planted background batch releasing output: early frames",
            Box::new(|| scenario(out, "silence-bg-none-2s-release-ahead", seed)),
        ),
        (
            "PoC-E, planted queue that holds nothing: early frames at the switch",
            Box::new(|| scenario(out, "poc-e-queue-passthrough", seed)),
        ),
        (
            "crash point after-commit, killed while held: the new generation, whole",
            Box::new(|| scenario(out, "crash-after-commit", seed)),
        ),
        (
            "planted promote-without-redo at mid-apply: the RAM oracle names a page",
            Box::new(|| scenario(out, "crash-mid-apply-no-redo", seed)),
        ),
        (
            "planted ACK before the redo record, killed there: the standby activates E-1",
            Box::new(|| scenario(out, "crash-ack-before-commit", seed)),
        ),
        (
            "planted device-state delta against the wrong base: the standby refuses it",
            Box::new(|| scenario(out, "poc-c-dev-delta-base", seed)),
        ),
        (
            "forged heartbeat from outside the tunnel: unheard with the source filter, taken for the primary without it",
            Box::new(|| scenario(out, "forge-heartbeat", seed)),
        ),
        (
            "forged claim from outside the tunnel: unheard with the source filter, granted without it",
            Box::new(|| scenario(out, "forge-claim", seed)),
        ),
        (
            "forged batch ack injected from outside the tunnel: unread with the source filter, read without it",
            Box::new(|| scenario(out, "forge-ack", seed)),
        ),
        (
            "node agents with every address on the tunnel: failover PASS, the witness hears the primary through it",
            Box::new(|| scenario(out, "node-tunnel", seed)),
        ),
        (
            "teardown: holder killed",
            Box::new(|| teardown(out, Victim::Holder)),
        ),
        (
            "teardown: driver killed",
            Box::new(|| teardown(out, Victim::Driver)),
        ),
    ];
    // Bounded by wall-clock timeouts (the 50 ms detector, the liveness and
    // unprotected bounds, re-protection inside the client's acks): beside
    // other journeys on a loaded host they miss them (TASK-0172: five of
    // these failed four at a time at load ~85, none one at a time).
    let timed: Vec<Step> = vec![
        (
            "production path: fused cuts, no vmdesc, detector promotion through the witness; a failed fused cut retried",
            Box::new(|| scenario(out, "poc-c-production", seed)),
        ),
        (
            "witness and fence: replication partition, fenced, granted, promoted; witness restart",
            Box::new(|| scenario(out, "fence-partition", seed)),
        ),
        (
            "planted witness granting before the fence: promoted-before-kill",
            Box::new(|| scenario(out, "fence-grant-before-fence", seed)),
        ),
        (
            "planted standby promoting before its claim: promoted-before-kill",
            Box::new(|| scenario(out, "fence-promote-without-grant", seed)),
        ),
        (
            "delayed ack in flight at the partition: the fence drops the late release",
            Box::new(|| scenario(out, "fence-delayed-ack", seed)),
        ),
        (
            "planted fence that cuts nothing: the late release gives two emitters",
            Box::new(|| scenario(out, "fence-delayed-ack-no-fence", seed)),
        ),
        (
            "standby's receiver killed, links up: a stream error is a lost standby, the primary goes sole and serves on",
            Box::new(|| scenario(out, "fence-receiver-killed", seed)),
        ),
        (
            "planted primary releasing before the sole grant: the sole check bites",
            Box::new(|| scenario(out, "fence-standby-killed-unprotected", seed)),
        ),
        (
            "re-protection by the nodes: three standby losses each re-seeded, then a failover by the detector (checker and gate oracle)",
            Box::new(|| scenario(out, "reprotect-cycles", seed)),
        ),
        (
            "primary node restarted at once while the lease names it: comes back a standby, no fresh guest; the standby takes over (checker)",
            Box::new(|| scenario(out, "failover-restart-now", seed)),
        ),
        (
            "planted node that boots a fresh guest on every start: the restarted primary runs an empty guest",
            Box::new(|| scenario(out, "failover-restart-now-fresh-boot", seed)),
        ),
        (
            "partition: the fenced old primary returns after promotion and emits nothing",
            Box::new(|| scenario(out, "partition-old-primary-returns", seed)),
        ),
        (
            "nobody reaches the witness: the standby never promotes, the primary never goes sole",
            Box::new(|| scenario(out, "fence-witness-unreachable", seed)),
        ),
        (
            "stale standby after the primary went sole: refused stale-term at the kill by a restarted witness, ends non-zero",
            Box::new(|| scenario(out, "weather-data-down-kill", seed)),
        ),
        (
            "hung QEMU on a live primary: its stalled liveness query is detected, fenced, promoted",
            Box::new(|| scenario(out, "fence-freeze-qemu", seed)),
        ),
        (
            "QEMU dies on a live primary: its supervisor says so, the standby claims at once (qemu-gone), fenced, promoted",
            Box::new(|| scenario(out, "partition-qemu-dies", seed)),
        ),
        (
            "primary's client uplink unplugged: it says so, the standby (uplink up) claims at once, is granted and promoted",
            Box::new(|| scenario(out, "partition-client-cut", seed)),
        ),
        (
            "planted primary stepping down while the standby's uplink is down: the witness refuses, the primary serves",
            Box::new(|| scenario(out, "partition-client-cut-standby-down", seed)),
        ),
        (
            "failed self-check on a primary serving under the witness: it degrades to unprotected, reports, serves on",
            Box::new(|| scenario(out, "fence-self-check", seed)),
        ),
        (
            "8 GiB live seed: seed pass 1 holds QEMU's main loop only in short steps (echo waits in it under half its sync)",
            Box::new(|| scenario(out, "seed-pass-hold", seed)),
        ),
        (
            "witness flap while every release reads the lease: it heals on time, the held reply goes out",
            Box::new(|| scenario(out, "witness-flap-heals", seed)),
        ),
        (
            "PoC-J: primary isolated, fenced, granted; then re-emit and inject",
            Box::new(|| scenario(out, "pocj-isolate", seed)),
        ),
        (
            "planted re-emission before the fence, on commit: two emitters",
            Box::new(|| scenario(out, "pocj-early-reemit", seed)),
        ),
    ];
    let last: Vec<Step> = vec![(
        "journeys re-judged from their directories alone",
        Box::new(|| replay_journeys(out)),
    )];
    let mut failed: Vec<&str> = first.iter().filter_map(run_step).collect();
    failed.extend(run_pool(&steps, jobs));
    failed.extend(timed.iter().filter_map(run_step));
    failed.extend(last.iter().filter_map(run_step));
    if failed.is_empty() {
        eprintln!(
            "bennu-rig: selftest passed ({} checks, {jobs} at a time); artifacts in {}",
            first.len() + steps.len() + timed.len() + last.len(),
            out.display()
        );
        Ok(())
    } else {
        Err(format!("selftest failed: {}", failed.join("; ")))
    }
}
