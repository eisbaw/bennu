//! PoC-I journeys (TASK-0078) over the archive log (`archive.rs`).
//!
//! `poci-pitr`: point-in-time restore. PoC-C batches cut periodic for
//! [`PITR_EPOCHS`] epochs, no client (as the oracle runs); the receiver
//! keeps the hot generation in a RAM file no QEMU maps and archives each
//! record; the supervisor keeps a plain copy of RAM at each cut (the
//! newest two) and each cut's device state. Then, with the primary still
//! running:
//!
//! - G = last - 1 (a generation behind the head) is folded from the seed
//!   and every record after it, written into the RAM file of a fresh
//!   resident QEMU (`-S -incoming defer`, never loaded before) and
//!   compared, before any load, with the primary's copy at G: the
//!   full-state oracle names each differing page by guest address. The
//!   honest fold is compared too in the planted run.
//! - Compaction writes G as `key-G`; the head is restored from it and its
//!   one record and compared with the copy at the head.
//! - The fresh QEMU loads G's ROM blocks and device state, saves it back,
//!   and that state is compared with the primary's at G, modulo
//!   `acceptance/devstate.ignore`.
//! - Honest run only: the primary is killed and the restored QEMU runs on
//!   (`cont`, announce); its guest must answer a query (end 0: no client
//!   ran). That is a delayed follower promoted at G.
//!
//! `poci-pitr-wrong-squash`: the fold applies records newest first, so a
//! page keeps its oldest version. The oracle must name exactly the pages
//! where that fold differs from the honest one (outcome
//! `names-wrong-squash`). Writes `pitr`.
//!
//! Eval runs with `-log` (`poc.rs` `parse_eval`) archive every record of a
//! production-path run and [`measure_log`] reports the log's growth and
//! the cost of compacting it.

use std::fs::{self, OpenOptions};
use std::path::Path;
use std::time::Duration;

use bennu_harness::rig_log::RigEvent;

use crate::archive::{self, Order};
use crate::oracle;
use crate::poc::{
    DEVSTATE_IGNORE, ORACLE_EXPECTED, POLL, RAM, SUPERVISOR_TIMEOUT, SupArgs, Variant,
    install_gate, oracle_case, read, start_receiver, start_resident, start_supervisor,
    stop_receiver,
};
use crate::promote;
use crate::rig::{Result, Rig, write_new};
use crate::scenarios::{ensure, harness, query_node, say};
use crate::topology::{GUEST_IP, GUEST_MAC, PRIMARY, STANDBY};

/// The log directory, in the standby's store.
pub const ARCHIVE_DIR: &str = "archive";
/// The standby's tmpfs limit when it archives: the writer workload logs
/// up to about 100 MB/s on an unshaped link (PoC-H raw writer).
pub const ARCHIVE_TMPFS: &str = "16g";
/// Cuts of the PITR journey; G is the one before the last.
const PITR_EPOCHS: u64 = 8;
const ANNOUNCE_TIMEOUT: Duration = Duration::from_secs(10);

fn ram_len() -> usize {
    (crate::qemu::RAM_MIB as usize) << 20
}

/// Guest addresses of the pages where `a` and `b` differ, ascending. Pure.
fn differing_gpas(a: &[u8], b: &[u8]) -> Result<Vec<u64>> {
    Ok(oracle::ram_diff(a, b)?.iter().map(|d| d.gpa).collect())
}

fn read_file(p: &Path) -> Result<Vec<u8>> {
    fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The RAM verdict of the PITR journey in `acceptance/oracle.expected`
/// words: `equal`; `names-wrong-squash` when the oracle names exactly the
/// pages the planted order changed (`planted`, non-empty); else
/// `differs-<n>-pages`. Pure.
fn pitr_outcome(named: &[u64], planted: Option<&[u64]>) -> String {
    match (named, planted) {
        ([], _) => "equal".into(),
        (n, Some(p)) if !p.is_empty() && n == p => "names-wrong-squash".into(),
        (n, _) => format!("differs-{}-pages", n.len()),
    }
}

/// `poci-pitr` and `poci-pitr-wrong-squash` (see the module doc).
pub fn pitr(out: &Path, scenario: &str, plant: bool) -> Result<()> {
    let want = oracle_case(ORACLE_EXPECTED, scenario)?;
    let order = if plant {
        Order::PlantedOldestWins
    } else {
        Order::NewestWins
    };
    let variant = Variant::C { cross_check: false };
    let mut rig = Rig::build(out)?;
    let primary_ram = rig.mount_tmpfs("primary-ram")?;
    let standby_ram = rig.mount_tmpfs("standby-ram")?;
    let restore_ram = rig.mount_tmpfs("restore-ram")?;
    let primary_file = primary_ram.join(RAM);
    let hot_file = standby_ram.join("hot.ram");
    let restore_file = restore_ram.join(RAM);
    let (keep_ram, keep_dev) = (primary_ram.join("keep-ram"), primary_ram.join("keep-dev"));
    let log_dir = standby_ram.join(ARCHIVE_DIR);
    rig.boot_vm(
        PRIMARY,
        GUEST_IP,
        GUEST_MAC,
        crate::qemu::Knobs::default(),
        Some(&primary_file),
    )?;
    install_gate(&mut rig, variant.gate(), false)?;
    rig.gate_hand_over()?;
    // The QEMU the restore goes into: fresh, paused, loads nothing until
    // the end.
    start_resident(&mut rig, out, &restore_file, crate::qemu::Knobs::default())?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&hot_file)
        .and_then(|f| f.set_len(ram_len() as u64))
        .map_err(|e| format!("{}: {e}", hot_file.display()))?;
    let log_arg = log_dir.to_string_lossy().into_owned();
    let mut recv = start_receiver(
        &mut rig,
        out,
        &standby_ram,
        Some(&hot_file),
        &["--archive", &log_arg],
    )?;
    let mut sup = start_supervisor(
        &mut rig,
        out,
        &primary_ram,
        &SupArgs {
            ram: Some(&primary_file),
            capture: variant.capture(),
            plant: None,
            policy: Some("periodic"),
            gate: Some(variant.gate().word()),
            epochs: Some(PITR_EPOCHS),
            reference: None,
            victim: None,
            keep_dev: Some(&keep_dev),
            keep_ram: Some(&keep_ram),
            crash_point: None,
            heartbeat: false,
            fuse: true,
            frames: false,
            pages: None,
            inflight: None,
            period_ms: None,
            preship: None,
            live_seed: None,
            swapped: None,
            seed_base: None,
            unprotected_after: None,
            background_ms: None,
        },
    )?;
    let done = sup.wait_line("done", SUPERVISOR_TIMEOUT)?;
    let head: u64 = done
        .rsplit(' ')
        .next()
        .and_then(|e| e.trim().parse().ok())
        .ok_or_else(|| format!("supervisor: '{done}' names no epoch"))?;
    // The receiver archives after the ACK the supervisor waited for.
    let deadline = std::time::Instant::now() + SUPERVISOR_TIMEOUT;
    while !archive::scan(&log_dir)?.records.contains(&head) {
        if std::time::Instant::now() > deadline {
            return Err(format!(
                "record {head} not archived within {SUPERVISOR_TIMEOUT:?}"
            ));
        }
        std::thread::sleep(POLL);
    }
    stop_receiver(&mut recv)?;
    let g = head - 1;
    let log = archive::scan(&log_dir)?;
    ensure(log.records == (1..=head).collect::<Vec<_>>(), || {
        format!("archive holds records {:?}, want 1..={head}", log.records)
    })?;

    // RAM at G, from the seed and the deltas, into the fresh QEMU's file.
    let r = archive::restore(&log_dir, g, ram_len(), order)?;
    let honest = archive::restore(&log_dir, g, ram_len(), Order::NewestWins)?;
    let deltas_pages: usize = (2..=g)
        .map(|e| -> Result<usize> {
            let h = archive::read_header(&log_dir.join(crate::delta::batch_name(e)))?;
            Ok(h.pages as usize)
        })
        .sum::<Result<usize>>()?;
    {
        use std::os::unix::fs::FileExt;
        let f = OpenOptions::new()
            .write(true)
            .open(&restore_file)
            .map_err(|e| format!("{}: {e}", restore_file.display()))?;
        f.write_all_at(&r.fold.ram, 0)
            .map_err(|e| format!("{}: {e}", restore_file.display()))?;
    }
    let reference_g = read_file(&keep_ram.join(format!("{g}.ram")))?;
    let restored_g = read_file(&restore_file)?;
    let ram_d = oracle::ram_diff(&reference_g, &restored_g)?;
    let named: Vec<u64> = ram_d.iter().map(|d| d.gpa).collect();
    let honest_named = differing_gpas(&reference_g, &honest.fold.ram)?;
    let planted = if plant {
        Some(differing_gpas(&honest.fold.ram, &r.fold.ram)?)
    } else {
        None
    };
    let outcome = pitr_outcome(&named, planted.as_deref());

    // Compaction: key-G, then the head from it and its one record.
    let (_, key, key_bytes, key_ns) = archive::compact(&log_dir, g, ram_len(), order)?;
    let from_key = archive::restore(&log_dir, head, ram_len(), order)?;
    let reference_head = read_file(&keep_ram.join(format!("{head}.ram")))?;
    let head_named = differing_gpas(&reference_head, &from_key.fold.ram)?;

    // Device state at G, loaded into the fresh QEMU and saved back.
    let blocks = restore_ram.join("blocks");
    let dev = restore_ram.join(format!("dev-{g}"));
    let resave = restore_ram.join("resaved.dev");
    fs::write(&blocks, &r.fold.blocks).map_err(|e| format!("{}: {e}", blocks.display()))?;
    fs::write(&dev, &r.fold.dev).map_err(|e| format!("{}: {e}", dev.display()))?;
    {
        let mut m = crate::poc::OnNode {
            rig: &mut rig,
            node: STANDBY,
        };
        promote::load_blocks(&mut m, &blocks)?;
        promote::load_device_state(&mut m, g, &dev)?;
        promote::device_save(&mut m, &resave)?;
    }
    let ignore = oracle::parse_ignore_list(DEVSTATE_IGNORE)?;
    let dev_c = oracle::dev_compare(
        &oracle::dev_state(&keep_dev.join(format!("{g}.dev")))?,
        &oracle::dev_state(&resave)?,
        &ignore,
    )?;

    let mut text = format!(
        "bennu-pitr 1\nsupervisor {done}\nhead {head}\ngeneration {g}\norder {order:?}\n\
         chain {}\nchain-bytes {}\nfold-ms {:.1}\ndelta-pages {deltas_pages}\n\
         planted-pages {}\noutcome {outcome}\n\
         # RAM at G: the primary's copy vs the fold in the fresh QEMU's file\n{}\
         # the honest fold at G vs the primary's copy\nhonest-differs {}\n\
         # compaction: {} ({key_bytes} bytes, {:.1} ms to encode and write); the head from it\n\
         head-chain {}\nhead-differs {}\n\
         # device state at G: the primary's cut vs the fresh QEMU after its load\n{}",
        r.chain.join(","),
        r.bytes,
        r.fold_ns as f64 / 1e6,
        planted.as_ref().map_or("-".into(), |p| p.len().to_string()),
        oracle::render_ram(&ram_d, 20),
        honest_named.len(),
        key.display(),
        key_ns as f64 / 1e6,
        from_key.chain.join(","),
        head_named.len(),
        oracle::render_compare(&dev_c),
    );
    say(&format!(
        "{scenario}: G={g} from {} ({} bytes, {:.0} ms): {}",
        r.chain.join(","),
        r.bytes,
        r.fold_ns as f64 / 1e6,
        oracle::render_ram(&ram_d, 3).trim_end().replace('\n', "; ")
    ));
    ensure(deltas_pages > 0, || {
        format!("pitr vacuous: the deltas up to G carried no pages\n{text}")
    })?;
    ensure(honest_named.is_empty(), || {
        format!("the honest fold at G differs from the primary's copy\n{text}")
    })?;
    ensure(dev_c.diffs.is_empty(), || {
        format!("device state at G differs from the primary's after the load\n{text}")
    })?;
    if !plant {
        ensure(head_named.is_empty(), || {
            format!("the head restored from key-{g} differs from the primary's copy\n{text}")
        })?;
        // A delayed follower promoted at G: the primary goes, G runs.
        rig.kill_node(PRIMARY, None)?;
        rig.qmp(STANDBY, r#"{"execute": "cont"}"#)?;
        rig.qmp(STANDBY, promote::ANNOUNCE_SELF)?;
        let t = bennu_harness::text::now_ns();
        rig.event(|t| RigEvent::Note {
            t,
            text: format!("{scenario}: restored generation {g} running on {STANDBY}"),
        })?;
        let h = harness(&rig)?;
        query_node(
            &mut rig,
            &h,
            out,
            STANDBY,
            Some(ANNOUNCE_TIMEOUT.as_millis() as u64),
        )?;
        let q = read(out, "query")?;
        let served = q.lines().any(|l| l.starts_with("end "));
        text.push_str(&format!(
            "# promoted at G: the guest's answer to a query\npromoted-served {served}\n\
             promoted-query-ms {}\n",
            (bennu_harness::text::now_ns() - t) / 1_000_000
        ));
        ensure(served, || {
            format!("the restored generation {g} did not answer once running:\n{q}")
        })?;
        say(&format!(
            "{scenario}: generation {g} promoted; its guest answers"
        ));
    }
    write_new(&out.join("pitr"), &text)?;
    ensure(outcome == want, || {
        format!("pitr outcome '{outcome}', acceptance/oracle.expected wants '{want}':\n{text}")
    })?;
    say(&format!(
        "{scenario}: outcome {outcome}, as acceptance/oracle.expected wants"
    ));
    Ok(())
}

/// Eval runs with `-log`: the log in `dir` after the run's promotion of
/// `promoted`. Records, bytes and the window they span (from the
/// receiver's `committed` stamps), the append cost per record (its
/// `archived ... ns` lines), and compaction of the whole log into one
/// keyframe at its newest record. Writes `archive`.
pub fn measure_log(out: &Path, dir: &Path, promoted: u64) -> Result<()> {
    let log = archive::scan(dir)?;
    let last = *log.records.last().ok_or("archive: no records")?;
    let bytes: u64 = log
        .records
        .iter()
        .map(|&e| {
            let p = dir.join(crate::delta::batch_name(e));
            fs::metadata(&p)
                .map(|m| m.len())
                .map_err(|e| format!("{}: {e}", p.display()))
        })
        .sum::<Result<u64>>()?;
    // Growth is the deltas': the seed is one RAM image, paid once.
    let seed = fs::metadata(dir.join(crate::delta::batch_name(log.records[0])))
        .map(|m| m.len())
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let rlog = read(out, "receiver.log")?;
    let committed: Vec<u64> = rlog
        .lines()
        .filter(|l| l.split(' ').nth(1) == Some("committed"))
        .filter_map(|l| l.split(' ').next()?.parse().ok())
        .collect();
    let mut append_ns: Vec<u64> = rlog
        .lines()
        .filter(|l| l.split(' ').nth(1) == Some("archived"))
        .filter_map(|l| l.rsplit(' ').next()?.parse().ok())
        .collect();
    append_ns.sort_unstable();
    let pct = |q: f64| {
        append_ns
            .get(((append_ns.len() as f64 - 1.0) * q).round() as usize)
            .copied()
            .unwrap_or(0)
    };
    let window_s = match (committed.first(), committed.last()) {
        (Some(a), Some(b)) if b > a => (b - a) as f64 / 1e9,
        _ => 0.0,
    };
    let (r, _, key_bytes, key_ns) = archive::compact(dir, last, ram_len(), Order::NewestWins)?;
    let text = format!(
        "bennu-archive 1\npromoted {promoted}\nrecords {}\nfirst {}\nlast {last}\nbytes {bytes}\nseed-bytes {seed}\n\
         window-s {window_s:.1}\ndelta-mb-per-s {:.2}\nappend-ns-p50 {}\nappend-ns-p99 {}\n\
         append-ns-max {}\ncompact-fold-ms {:.0}\ncompact-write-ms {:.0}\nkey-bytes {key_bytes}\n\
         key-pages {}\n",
        log.records.len(),
        log.records[0],
        if window_s > 0.0 {
            (bytes - seed) as f64 / 1e6 / window_s
        } else {
            0.0
        },
        pct(0.5),
        pct(0.99),
        append_ns.last().copied().unwrap_or(0),
        r.fold_ns as f64 / 1e6,
        key_ns as f64 / 1e6,
        r.fold.pages.len(),
    );
    write_new(&out.join("archive"), &text)?;
    say(&format!(
        "log: {} records, {:.1} MB over {window_s:.1} s; append p50 {} ns; compaction to \
         key-{last}: fold {:.0} ms + write {:.0} ms, {:.1} MB",
        log.records.len(),
        bytes as f64 / 1e6,
        pct(0.5),
        r.fold_ns as f64 / 1e6,
        key_ns as f64 / 1e6,
        key_bytes as f64 / 1e6
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outcome_names_the_wrong_squash_only_on_an_exact_match() {
        assert_eq!(pitr_outcome(&[], None), "equal");
        assert_eq!(pitr_outcome(&[], Some(&[0x1000])), "equal");
        assert_eq!(
            pitr_outcome(&[0x1000, 0x5000], Some(&[0x1000, 0x5000])),
            "names-wrong-squash"
        );
        assert_eq!(
            pitr_outcome(&[0x1000], Some(&[0x1000, 0x5000])),
            "differs-1-pages"
        );
        assert_eq!(pitr_outcome(&[0x1000], None), "differs-1-pages");
        assert_eq!(pitr_outcome(&[0x1000], Some(&[])), "differs-1-pages");
    }
}
