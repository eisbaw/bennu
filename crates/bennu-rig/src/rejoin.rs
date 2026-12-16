//! TASK-0116: the fenced old primary rejoins as the new primary's standby.
//!
//! Runs after a `pocj-isolate` journey passed: the old primary (node
//! `primary`) was fenced on ack K and still runs, cut off; the standby
//! (node `standby`) was promoted from generation G, a copy of which its
//! receiver kept (`--keep-generation`).
//!
//! The falsifier ([`falsify`]): stop the old QEMU and ask it which pages
//! may differ from what its standby held (`x-bennu-dirty`: dirty since
//! its last cut, plus what that cut carried, in case the standby never
//! committed it). Every page where its RAM file differs from G must be
//! one of them; otherwise a delta rejoin would be unsound and the run
//! fails naming the pages outside. Its control: the dirty bitmap alone
//! (`last-cut: false`) is reported too; it misses pages whenever the old
//! primary's last cut never reached the standby's commit, which shows the
//! check can fail. Writes `rejoin-falsifier`.
//!
//! The rejoin ([`rejoin`]): kill the old QEMU, keep its RAM file (delta)
//! or give the new standby a fresh one (full), lift the fence on its
//! replication link only, start a resident standby QEMU and a receiver
//! on the old primary's node, and a supervisor on the new primary that
//! live-seeds it: in the delta case the first pass ships the new
//! primary's pages dirtied since promotion (it tracks from the redo on,
//! `--track`) plus the old primary's named set (`--seed-base`), in the
//! full case every non-zero page. Time to re-protection: the old
//! primary's dirty set read, plus kill .. the first cut acknowledged by
//! the rejoined standby (the falsifier's diff is test work, left out).
//! The rejoined standby's RAM must equal the new primary's at that first
//! cut (reference copy, as `poc-c-oracle`). Writes `rejoin/` and
//! `rejoin/result`, which also counts the pages the old primary's set
//! added to the new primary's (`base-added-pages`): on this rig's
//! deterministic guests the new primary, restarted from G and running
//! longer, rewrites a superset of them, so it is 0 and a plant leaving
//! the set out cannot bite; the set is the safety net for guests whose
//! two copies diverge.
//!
//! The second failover (`failover`): instead of stopping after the
//! compared cut, the new primary stays protected by the rejoined standby
//! (default cut policy); a fresh client runs transactions against it; on
//! its ack K the rig kills the new primary (links cut, QEMU killed),
//! lifts the fence on the old primary's links and promotes the rejoined
//! standby itself (redo, ROM blocks, device state, cont, announce). The
//! client must finish on the same connection, and the promoted node must
//! hold every ID it saw acknowledged (`rejoin/second-failover`). Judged
//! on the client's log and the promoted node's query (the acceptance
//! signal), not by the checker, whose run directory is the first
//! journey's.

use std::path::Path;
use std::time::Duration;

use bennu_harness::client_log::{ClientLog, EndReason};
use bennu_harness::ids::{Difference, compare};
use bennu_harness::query::{QueryOutcome, QueryResult};
use bennu_harness::text::now_ns;

use crate::delta::PAGE;
use crate::oracle;
use crate::poc::{
    SupArgs, read_index, start_receiver_on, start_supervisor, stop_receiver, wait_applied,
};
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{ensure, say};
use crate::topology::{GUEST_IP, GUEST_MAC, PRIMARY, STANDBY};

/// What follows the isolate journey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The falsifier only.
    Falsify,
    /// The falsifier, then the rejoin: `delta` keeps the old RAM file and
    /// ships the union of the two dirty sets, else a full live seed into
    /// a fresh file (the baseline). `failover`: then the second failover;
    /// else one cut, compared unless `!compare` (a big guest: the copy of
    /// RAM at the cut would not fit beside the others on the tmpfs).
    Rejoin {
        delta: bool,
        failover: bool,
        compare: bool,
    },
}

/// What the second failover needs from the first journey.
pub struct Journey<'a> {
    pub harness: &'a Path,
    pub sched: &'a crate::schedule::Schedule,
}

/// The scenario of a `rejoin-*` name and its guest: `-m<MiB>` after
/// `rejoin-delta` or `rejoin-full` sizes it. Pure.
pub fn parse(name: &str) -> Result<(&'static str, crate::qemu::Knobs)> {
    const BASES: [&str; 4] = [
        "rejoin-falsify",
        "rejoin-delta",
        "rejoin-full",
        "rejoin-delta-failover",
    ];
    let want = || {
        format!(
            "{name}: want one of {} or rejoin-<delta|full>-m<MiB>",
            BASES.join(", ")
        )
    };
    let mut knobs = crate::qemu::Knobs::default();
    if let Some(b) = BASES.into_iter().find(|b| *b == name) {
        return Ok((b, knobs));
    }
    let (base, mib) = ["rejoin-delta", "rejoin-full"]
        .into_iter()
        .find_map(|b| Some((b, name.strip_prefix(b)?.strip_prefix("-m")?)))
        .ok_or_else(want)?;
    knobs.machine.ram_mib = mib.parse().ok().filter(|n| *n > 0).ok_or_else(want)?;
    Ok((base, knobs))
}

/// Live seed passes of a rejoin: as the live-seed journeys.
const PASSES: u8 = 2;
/// Bounds the rejoin's first cut (its seed included).
const READY_TIMEOUT: Duration = Duration::from_secs(60);

/// The new primary's side, after the journey.
pub struct NewPrimary<'a> {
    pub ram_dir: &'a Path,
    pub ram_file: &'a Path,
    pub knobs: crate::qemu::Knobs,
}

/// The promoted generation the receiver keeps, on the standby's tmpfs.
pub const GENERATION: &str = "generation.ram";

/// The old primary's side, after the journey.
pub struct OldPrimary<'a> {
    /// Its RAM tmpfs and the shared RAM file on it.
    pub ram_dir: &'a Path,
    pub ram_file: &'a Path,
    pub ram_size: u64,
}

/// The falsifier (see the module doc). Leaves the old QEMU stopped;
/// returns the page indices `x-bennu-dirty` named and how long the stop
/// and that read took, ns.
pub fn falsify(
    rig: &mut Rig,
    out: &Path,
    old: &OldPrimary,
    generation: &Path,
) -> Result<(Vec<u64>, u64)> {
    let t0 = now_ns();
    rig.qmp(PRIMARY, r#"{"execute": "stop"}"#)?;
    let mut dirty_set = |name: &str, last_cut: bool| -> Result<(Vec<u64>, String)> {
        let file = old.ram_dir.join(name);
        let reply = rig.qmp(
            PRIMARY,
            &format!(
                r#"{{"execute": "x-bennu-dirty", "arguments": {{"filename": "{}", "last-cut": {last_cut}}}}}"#,
                file.display()
            ),
        )?;
        Ok((read_index(&file)?, reply))
    };
    let (named, reply) = dirty_set("old-dirty", true)?;
    let read_ns = now_ns() - t0;
    let (bitmap_only, _) = dirty_set("old-dirty-bitmap-only", false)?;
    let n = |k: &str| crate::qmp::field_u64(&reply, k);
    let differ: Vec<u64> = oracle::ram_diff_files(generation, old.ram_file)?
        .iter()
        .map(|d| oracle::offset(d.gpa, old.ram_size) / PAGE as u64)
        .collect();
    let outside = outside(&differ, &named);
    let control = outside_count(&differ, &bitmap_only);
    let text = format!(
        "bennu-rejoin-falsifier 1\ndiffering-pages {}\nnamed-pages {} dirty {} last-cut {}\n\
         control-outside-bitmap-only {control}\noutside {}\n{}",
        differ.len(),
        named.len(),
        n("dirty")?,
        n("last-cut")?,
        outside.len(),
        outside
            .iter()
            .take(20)
            .map(|p| format!("outside-page-offset {:#x}\n", p * PAGE as u64))
            .collect::<String>()
    );
    write_new(&out.join("rejoin-falsifier"), &text)?;
    say(&format!("rejoin falsifier: {}", text.replace('\n', "; ")));
    ensure(outside.is_empty(), || {
        format!(
            "unsound: {} page(s) of the old primary differ from the promoted generation but \
             are not in its dirty set\n{text}",
            outside.len()
        )
    })?;
    // Not vacuous: the old primary wrote after the generation it lost.
    ensure(!differ.is_empty(), || {
        format!("falsifier vacuous: the old primary's RAM equals the generation\n{text}")
    })?;
    Ok((named, read_ns))
}

/// The rejoin (see the module doc), once [`falsify`] stopped the old
/// QEMU and named its pages (`named`, read in `read_ns`).
pub fn rejoin(
    rig: &mut Rig,
    out: &Path,
    old: &OldPrimary,
    new: &NewPrimary,
    mode: Mode,
    journey: &Journey,
    (named, read_ns): (Vec<u64>, u64),
) -> Result<()> {
    let Mode::Rejoin {
        delta,
        failover,
        compare,
    } = mode
    else {
        return Err("rejoin: not a rejoin mode".into());
    };
    let dir = out.join("rejoin");
    std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let kill_t = now_ns();
    rig.remove_guest(PRIMARY)?;
    let ram = if delta {
        old.ram_file.to_path_buf()
    } else {
        old.ram_dir.join("fresh.ram")
    };
    // The fence stays on the old primary's uplink: a standby emits nothing.
    rig.restore("primary-repl")?;
    rig.restart_incoming(PRIMARY, GUEST_IP, GUEST_MAC, new.knobs, &ram)?;
    rig.qmp(PRIMARY, crate::supervisor::X_IGNORE_SHARED)?;
    rig.qmp(PRIMARY, crate::poc::ANNOUNCE_OFF)?;
    let qemu_t = now_ns();
    let store = old.ram_dir.join("rejoin-store");
    std::fs::create_dir(&store).map_err(|e| format!("{}: {e}", store.display()))?;
    let mut recv = start_receiver_on(rig, &dir, &store, Some(&ram), &[], PRIMARY)?;
    rig.set_gate_log(&dir.join("gate.log"));
    rig.gate_install_queue(STANDBY, crate::gate::LIMIT_BYTES, false)?;
    // TASK-0135: how long the guest's output waits across the seed;
    // started after the install, whose window would make an echo reply
    // an unknown frame (FORMATS.md "Gate gaps").
    let pinger = crate::poc::start_seed_pinger(rig, &dir)?;
    rig.gate_hand_over()?;
    let base = old.ram_dir.join("seed-base");
    if delta {
        let le: Vec<u8> = named.iter().flat_map(|p| p.to_le_bytes()).collect();
        std::fs::write(&base, le).map_err(|e| format!("{}: {e}", base.display()))?;
    }
    let reference = new.ram_dir.join("rejoin-reference.ram");
    let receiver_t = now_ns();
    let mut sup = start_supervisor(
        rig,
        out,
        new.ram_dir,
        &SupArgs {
            ram: Some(new.ram_file),
            capture: Some("cut"),
            plant: None,
            // One cut, compared: the first after the seed; or protection
            // under the default policy for the second failover.
            policy: (!failover).then_some("periodic"),
            gate: Some("queue"),
            epochs: (!failover).then_some(1),
            reference: (!failover && compare).then_some(reference.as_path()),
            victim: None,
            keep_dev: None,
            keep_ram: None,
            crash_point: None,
            heartbeat: false,
            fuse: true,
            frames: false,
            pages: None,
            inflight: None,
            period_ms: None,
            preship: None,
            live_seed: Some(PASSES),
            swapped: Some(&dir),
            seed_base: delta.then_some(base.as_path()),
            unprotected_after: None,
            background_ms: None,
        },
    )?;
    let ready = sup.wait_line("ready", READY_TIMEOUT)?;
    crate::poc::stop_seed_pinger(pinger, &dir)?;
    let ready_t = now_ns();
    let (done, differ) = if failover {
        ("protecting".to_string(), Vec::new())
    } else {
        let done = sup.wait_line("done", READY_TIMEOUT)?;
        wait_applied(&dir, 1)?;
        stop_receiver(&mut recv)?;
        let differ = if compare {
            oracle::ram_diff_files(&reference, &ram)?
        } else {
            Vec::new()
        };
        (done, differ)
    };
    let log = std::fs::read_to_string(dir.join("supervisor.log"))
        .map_err(|e| format!("{}/supervisor.log: {e}", dir.display()))?;
    let seed: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("seed-pass "))
        .collect();
    let field = |l: &str, k: &str| -> u64 {
        let w: Vec<&str> = l.split(' ').collect();
        w.iter()
            .position(|x| *x == k)
            .and_then(|i| w.get(i + 1)?.parse().ok())
            .unwrap_or(0)
    };
    let seed_pages: u64 = seed.iter().map(|l| field(l, "pages")).sum();
    let seed_bytes: u64 = seed.iter().map(|l| field(l, "bytes")).sum();
    // Pass 1 of a delta: the union's size against QEMU's own set.
    let base_added = seed
        .first()
        .filter(|_| delta)
        .map_or(0, |l| field(l, "pages").saturating_sub(field(l, "dirty")));
    let first = log
        .lines()
        .find(|l| l.starts_with("epoch 1 "))
        .ok_or("rejoin: supervisor.log has no epoch 1")?;
    let ms = |ns: u64| ns as f64 / 1e6;
    let text = format!(
        "bennu-rejoin 1\nmode {}\nnamed-pages {}\nold-dirty-read-ms {:.1}\n\
         kill-to-qemu-ready-ms {:.1}\nreceiver-and-gate-ms {:.1}\nseed-and-first-cut-ms {:.1}\n\
         reprotected-ms {:.1}\nseed-pages {seed_pages}\nseed-bytes {seed_bytes}\n\
         base-added-pages {base_added}\n\
         first-cut-pages {} bytes {}\nsupervisor {ready}; {done}\n{}\
         # RAM of the new primary at the first cut vs the rejoined standby's file\n{}",
        if delta { "delta" } else { "full" },
        named.len(),
        ms(read_ns),
        ms(qemu_t - kill_t),
        ms(receiver_t - qemu_t),
        ms(ready_t - receiver_t),
        ms(read_ns + (ready_t - kill_t)),
        field(first, "pages"),
        field(first, "bytes"),
        seed.iter().map(|l| format!("{l}\n")).collect::<String>(),
        if failover || !compare {
            "not compared\n".to_string()
        } else {
            oracle::render_ram(&differ, 20)
        },
    );
    write_new(&dir.join("result"), &text)?;
    say(&format!("rejoin: {}", text.replace('\n', "; ")));
    ensure(seed_pages > 0, || {
        format!("rejoin vacuous: nothing seeded\n{text}")
    })?;
    ensure(differ.is_empty(), || {
        format!("the rejoined standby differs from the new primary at the first cut\n{text}")
    })?;
    if failover {
        second_failover(rig, &dir, &ram, &store, journey, &mut recv, &mut sup)?;
    }
    Ok(())
}

/// The second failover (see the module doc), once the rejoined standby
/// protects the new primary.
fn second_failover(
    rig: &mut Rig,
    dir: &Path,
    ram: &Path,
    store: &Path,
    journey: &Journey,
    recv: &mut std::process::Child,
    sup: &mut crate::poc::Supervisor,
) -> Result<()> {
    use crate::scenarios::{
        POSITIVE_REPLY_TIMEOUT_MS, fresh_nonce, query_node_to, spawn_journey_client, wait_kill_ack,
    };
    let mut sched = journey.sched.clone();
    sched.faults.clear();
    let manifest = bennu_harness::manifest::Manifest {
        nonce: fresh_nonce(journey.harness)?,
        min_acks_before_kill: sched.kill_after_ack,
        primary: STANDBY.into(),
        standbys: vec![PRIMARY.into()],
        links: Vec::new(),
        crash_point: None,
        expect: None,
    };
    let mut client = spawn_journey_client(
        rig,
        journey.harness,
        dir,
        &manifest,
        &sched,
        POSITIVE_REPLY_TIMEOUT_MS,
        None,
    )?;
    let trigger = wait_kill_ack(rig, &mut client, dir, &sched).map_err(|e| sup.explain(e))?;
    let kill_t = rig.kill_node(STANDBY, Some(trigger.seq))?;
    let st = sup.end()?;
    say(&format!(
        "second failover: new primary killed on ack {}; supervisor {st}",
        trigger.seq
    ));
    // The fence's cut is lifted; the replication link is up since the rejoin.
    for l in crate::topology::links_of(PRIMARY)
        .into_iter()
        .filter(|l| l != "primary-repl")
    {
        rig.restore(&l)?;
    }
    stop_receiver(recv)?;
    let p = crate::promote::resident(
        &mut crate::poc::OnNode { rig, node: PRIMARY },
        store,
        ram,
        &dir.join("receiver.log"),
        true,
        None,
        false,
        ("split-promote-cmd-ms", now_ns()),
        |_| Ok(now_ns()),
    )?;
    let status = client.wait().map_err(|e| format!("client wait: {e}"))?;
    query_node_to(rig, journey.harness, &dir.join("query"), PRIMARY, None)?;
    let read = |f: &str| {
        std::fs::read_to_string(dir.join(f)).map_err(|e| format!("{}/{f}: {e}", dir.display()))
    };
    let log = ClientLog::parse(&read("client.log")?, "client.log").map_err(|e| e.to_string())?;
    let q = QueryResult::parse(&read("query")?, "query").map_err(|e| e.to_string())?;
    let records = match &q.outcome {
        QueryOutcome::Records(r) => r.clone(),
        QueryOutcome::Error(e) => return Err(format!("second failover: query failed: {e}")),
    };
    // An ACK lost in the failover may leave a record never acknowledged:
    // only acknowledged IDs that are missing count.
    let missing: Vec<String> = compare(&log, &records)
        .iter()
        .filter(|d| matches!(d, Difference::Missing(_)))
        .map(Difference::line)
        .collect();
    let end = log.end().map(|(_, r, d)| (r, d.to_string()));
    let acks = log.acks().count();
    let next = log
        .acks()
        .find(|a| a.0 > kill_t)
        .map(|a| (a.0 - kill_t) / 1_000_000);
    let text = format!(
        "bennu-second-failover 1\nkill-on-ack {}\npromoted-epoch {}\nclient-exit {status}\n\
         client-end {:?}\nacks {acks}\nkill-to-next-reply-ms {next:?}\nmissing {}\n{}",
        trigger.seq,
        p.epoch,
        end,
        missing.len(),
        missing.iter().map(|m| format!("{m}\n")).collect::<String>()
    );
    write_new(&dir.join("second-failover"), &text)?;
    say(&format!("second failover: {}", text.replace('\n', "; ")));
    ensure(
        matches!(end, Some((EndReason::Done, _))) && missing.is_empty() && next.is_some(),
        || format!("second failover failed\n{text}"),
    )
}

/// The pages of `differ` not in `named` (ascending). Pure.
pub fn outside(differ: &[u64], named: &[u64]) -> Vec<u64> {
    differ
        .iter()
        .copied()
        .filter(|p| named.binary_search(p).is_err())
        .collect()
}

fn outside_count(differ: &[u64], named: &[u64]) -> usize {
    outside(differ, named).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_size_the_guest() {
        assert_eq!(
            parse("rejoin-delta").unwrap().1,
            crate::qemu::Knobs::default()
        );
        let (b, k) = parse("rejoin-full-m8192").unwrap();
        assert_eq!((b, k.machine.ram_mib), ("rejoin-full", 8192));
        assert!(parse("rejoin-falsify-m8192").is_err());
        assert!(parse("rejoin-delta-m0").is_err());
    }

    #[test]
    fn a_page_missing_from_the_named_set_is_outside() {
        assert!(outside(&[1, 5, 9], &[1, 5, 9, 12]).is_empty());
        assert_eq!(outside(&[1, 5, 9], &[1, 9]), [5]);
        assert_eq!(outside(&[3], &[]), [3]);
    }
}
