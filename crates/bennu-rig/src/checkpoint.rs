//! PoC-A checkpoint protocol, pure part (PRD stage 1): the framing of a
//! whole-machine checkpoint shipped over the replication link, the
//! periodic cut schedule, and the supervisor's per-epoch record. The IO is
//! in `supervisor.rs` (primary) and `receiver.rs` (standby).
//!
//! Transfer, one TCP connection from supervisor to receiver, one
//! checkpoint at a time:
//!
//! ```text
//! -> ckpt <epoch> <bytes>\n  then exactly <bytes> bytes of migration stream
//! <- stored <epoch>\n        once the receiver published it (rename)
//! ```
//!
//! The receiver refuses an epoch not higher than the last one it stored,
//! so an old checkpoint can never replace a newer one.

use std::fmt::Write as _;
use std::time::Duration;

/// The header line announcing one checkpoint.
pub fn header(epoch: u64, bytes: u64) -> String {
    format!("ckpt {epoch} {bytes}\n")
}

/// `(epoch, bytes)` of a header line (with or without its newline).
pub fn parse_header(line: &str) -> Result<(u64, u64), String> {
    match line.trim_end_matches('\n').split(' ').collect::<Vec<_>>()[..] {
        ["ckpt", e, b] => Ok((num(e, line)?, num(b, line)?)),
        _ => Err(format!(
            "checkpoint header: want 'ckpt <epoch> <bytes>', got '{}'",
            line.trim_end()
        )),
    }
}

/// The receiver's acknowledgement: `epoch` is published.
pub fn ack(epoch: u64) -> String {
    format!("stored {epoch}\n")
}

/// Check an acknowledgement line names `epoch`.
pub fn check_ack(line: &str, epoch: u64) -> Result<(), String> {
    match line.trim_end_matches('\n').split(' ').collect::<Vec<_>>()[..] {
        ["stored", e] if num(e, line)? == epoch => Ok(()),
        _ => Err(format!(
            "checkpoint ack: want 'stored {epoch}', got '{}'",
            line.trim_end()
        )),
    }
}

fn num(s: &str, line: &str) -> Result<u64, String> {
    s.parse()
        .map_err(|_| format!("'{s}' is not a number in '{}'", line.trim_end()))
}

/// File name of a stored checkpoint of `epoch` on the standby.
pub fn stored_name(epoch: u64) -> String {
    format!("ckpt-{epoch}")
}

/// The epoch of a stored checkpoint's file name.
pub fn epoch_of_name(name: &str) -> Result<u64, String> {
    name.strip_prefix("ckpt-")
        .and_then(|e| e.parse().ok())
        .ok_or_else(|| format!("'{name}' is not a stored checkpoint name (ckpt-<epoch>)"))
}

/// The periodic cut policy (PRD decision 8, "periodic"): ticks every
/// `period` from the start; a tick that passes while the previous epoch is
/// still unacknowledged is skipped, not queued.
///
/// Given the index of the last tick a cut was taken at and the time since
/// the start (`elapsed`) once the supervisor is free again, returns the
/// index of the next tick to cut at and how many ticks were skipped.
pub fn next_tick(last: u64, elapsed: Duration, period: Duration) -> (u64, u64) {
    let p = period.as_nanos().max(1);
    // The first tick at or after `elapsed`, and never the same tick twice.
    let due = elapsed.as_nanos().div_ceil(p) as u64;
    let next = due.max(last + 1);
    (next, next - last - 1)
}

/// What the supervisor did in one epoch, stamped with CLOCK_REALTIME ns.
/// Every stamp is taken by the supervisor process, outside the guest
/// (kvmclock hides pauses from the guest).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpochRecord {
    pub epoch: u64,
    /// Ticks skipped before this cut because the previous epoch was busy.
    pub skipped: u64,
    /// QMP `stop` sent.
    pub stop_t: u64,
    /// QMP `stop` returned: the vCPU is stopped.
    pub stopped_t: u64,
    /// The gate closed the epoch (`plug block` returned).
    pub blocked_t: u64,
    /// QMP `migrate` to the checkpoint file sent.
    pub migrate_t: u64,
    /// `query-migrate` first said `completed`.
    pub completed_t: u64,
    /// QMP `cont` about to be sent (the gate's `cont` mark).
    pub cont_t: u64,
    /// QMP `cont` returned: the vCPU runs again.
    pub resumed_t: u64,
    /// Size of the checkpoint file.
    pub bytes: u64,
    /// QEMU's own `total-time` and `downtime` of the migration, ms.
    pub qemu_total_ms: u64,
    pub qemu_downtime_ms: u64,
    /// Checkpoint written to the replication socket (`None`: not shipped,
    /// the planted early release).
    pub shipped_t: Option<u64>,
    /// The standby's `stored` line read.
    pub acked_t: Option<u64>,
    /// The gate's release mark.
    pub released_t: u64,
    /// Delta mode (PoC-A2): page compare started and finished (it runs
    /// while QEMU saves device state), the changed pages found, and the
    /// batch encoded (after cont). `None` in full mode.
    pub compare_t: Option<u64>,
    pub compared_t: Option<u64>,
    pub pages: Option<u64>,
    pub encoded_t: Option<u64>,
    /// PoC-C (`x-bennu-cut`): pages QEMU reported dirty; its own split of
    /// the cut (device save, final dirty sync, page copy), microseconds;
    /// with the cross-check, the pages the compare found changed and those
    /// of them missing from the batch.
    pub dirty: Option<u64>,
    pub save_us: Option<u64>,
    pub sync_us: Option<u64>,
    pub copy_us: Option<u64>,
    /// Threads that copied the pages (`copy-threads`: 1, or the fork's
    /// parallel copy of a large cut).
    pub copy_threads: Option<u64>,
    pub changed: Option<u64>,
    pub missed: Option<u64>,
    /// Cut policy (PoC-D): what triggered this cut (`policy::Trigger`
    /// word), when the supervisor decided, and under `output` the frames
    /// the trigger saw held.
    pub trigger: Option<String>,
    pub trigger_t: Option<u64>,
    pub held: Option<u64>,
    /// PoC-C: bytes of the whole device state (the batch may carry it as
    /// a shorter delta).
    pub dev_bytes: Option<u64>,
    /// The gate's release call (release plus the drop check), microseconds.
    pub release_us: Option<u64>,
    /// PoC-H, encoded pages: the encode's wall time (after cont),
    /// microseconds; the pages that equal their base (zlz4: zero pages);
    /// with a shadow, the bytes that differ from it over the batch's pages.
    pub enc_us: Option<u64>,
    pub enc_same: Option<u64>,
    pub chg_bytes: Option<u64>,
    /// The supervisor's CPU time (its main thread) from the trigger to the
    /// release, microseconds.
    pub cpu_us: Option<u64>,
    /// PoC-F: pre-ship rounds run in this epoch before its cut, and the
    /// pages and bytes (messages as sent) they shipped ahead of it.
    pub pre_rounds: Option<u64>,
    pub pre_pages: Option<u64>,
    pub pre_bytes: Option<u64>,
    /// Fused cut: QEMU's own stamps (CLOCK_REALTIME ns) of the command's
    /// entry, the vCPUs paused, the resume notifiers done and the vCPUs
    /// told to run; and of save-us, the vCPU register read, microseconds.
    pub entry_t: Option<u64>,
    pub paused_t: Option<u64>,
    pub notified_t: Option<u64>,
    pub started_t: Option<u64>,
    pub cpusync_us: Option<u64>,
}

impl EpochRecord {
    /// One line of `supervisor.log`: `epoch <n>` then `<key> <value>` pairs.
    pub fn line(&self) -> String {
        let opt = |v: Option<u64>| v.map_or("none".to_string(), |t| t.to_string());
        let mut s = String::new();
        let _ = writeln!(
            s,
            "epoch {} skipped {} stop-t {} stopped-t {} blocked-t {} migrate-t {} completed-t {} \
             cont-t {} resumed-t {} bytes {} qemu-total-ms {} qemu-downtime-ms {} shipped-t {} \
             acked-t {} released-t {} compare-t {} compared-t {} pages {} encoded-t {} dirty {} save-us {} \
             sync-us {} copy-us {} changed {} missed {} trigger {} trigger-t {} held {} release-us {} \
             dev-bytes {} enc-us {} enc-same {} chg-bytes {} cpu-us {} pre-rounds {} pre-pages {} \
             pre-bytes {} entry-t {} paused-t {} notified-t {} started-t {} cpusync-us {} copy-threads {}",
            self.epoch,
            self.skipped,
            self.stop_t,
            self.stopped_t,
            self.blocked_t,
            self.migrate_t,
            self.completed_t,
            self.cont_t,
            self.resumed_t,
            self.bytes,
            self.qemu_total_ms,
            self.qemu_downtime_ms,
            opt(self.shipped_t),
            opt(self.acked_t),
            self.released_t,
            opt(self.compare_t),
            opt(self.compared_t),
            opt(self.pages),
            opt(self.encoded_t),
            opt(self.dirty),
            opt(self.save_us),
            opt(self.sync_us),
            opt(self.copy_us),
            opt(self.changed),
            opt(self.missed),
            self.trigger.as_deref().unwrap_or("none"),
            opt(self.trigger_t),
            opt(self.held),
            opt(self.release_us),
            opt(self.dev_bytes),
            opt(self.enc_us),
            opt(self.enc_same),
            opt(self.chg_bytes),
            opt(self.cpu_us),
            opt(self.pre_rounds),
            opt(self.pre_pages),
            opt(self.pre_bytes),
            opt(self.entry_t),
            opt(self.paused_t),
            opt(self.notified_t),
            opt(self.started_t),
            opt(self.cpusync_us),
            opt(self.copy_threads)
        );
        s
    }

    /// Parse a line written by [`EpochRecord::line`].
    pub fn parse(line: &str) -> Result<EpochRecord, String> {
        let w: Vec<&str> = line.split_whitespace().collect();
        if !w.len().is_multiple_of(2) || w.first() != Some(&"epoch") {
            return Err(format!("epoch record: bad line '{line}'"));
        }
        let get = |k: &str| -> Result<&str, String> {
            w.chunks(2)
                .find(|p| p[0] == k)
                .map(|p| p[1])
                .ok_or_else(|| format!("epoch record: no '{k}' in '{line}'"))
        };
        let n = |k: &str| -> Result<u64, String> { num(get(k)?, line) };
        let opt = |k: &str| -> Result<Option<u64>, String> {
            match get(k)? {
                "none" => Ok(None),
                v => num(v, line).map(Some),
            }
        };
        // Keys added for PoC-A2, PoC-C and PoC-D are absent from older logs: absent is none.
        let new = |k: &str| -> Result<Option<u64>, String> {
            match w.chunks(2).find(|p| p[0] == k).map(|p| p[1]) {
                None | Some("none") => Ok(None),
                Some(v) => num(v, line).map(Some),
            }
        };
        Ok(EpochRecord {
            epoch: n("epoch")?,
            skipped: n("skipped")?,
            stop_t: n("stop-t")?,
            stopped_t: n("stopped-t")?,
            blocked_t: n("blocked-t")?,
            migrate_t: n("migrate-t")?,
            completed_t: n("completed-t")?,
            cont_t: n("cont-t")?,
            resumed_t: n("resumed-t")?,
            bytes: n("bytes")?,
            qemu_total_ms: n("qemu-total-ms")?,
            qemu_downtime_ms: n("qemu-downtime-ms")?,
            shipped_t: opt("shipped-t")?,
            acked_t: opt("acked-t")?,
            released_t: n("released-t")?,
            compare_t: new("compare-t")?,
            compared_t: new("compared-t")?,
            pages: new("pages")?,
            encoded_t: new("encoded-t")?,
            dirty: new("dirty")?,
            save_us: new("save-us")?,
            sync_us: new("sync-us")?,
            copy_us: new("copy-us")?,
            changed: new("changed")?,
            missed: new("missed")?,
            trigger: w
                .chunks(2)
                .find(|p| p[0] == "trigger")
                .map(|p| p[1])
                .filter(|v| *v != "none")
                .map(String::from),
            trigger_t: new("trigger-t")?,
            held: new("held")?,
            release_us: new("release-us")?,
            dev_bytes: new("dev-bytes")?,
            enc_us: new("enc-us")?,
            enc_same: new("enc-same")?,
            chg_bytes: new("chg-bytes")?,
            cpu_us: new("cpu-us")?,
            pre_rounds: new("pre-rounds")?,
            pre_pages: new("pre-pages")?,
            pre_bytes: new("pre-bytes")?,
            entry_t: new("entry-t")?,
            paused_t: new("paused-t")?,
            notified_t: new("notified-t")?,
            started_t: new("started-t")?,
            cpusync_us: new("cpusync-us")?,
            copy_threads: new("copy-threads")?,
        })
    }

    /// The guest's pause, timed outside it: from `stop` sent to `cont`
    /// returned (an upper bound: the vCPU stops somewhere inside the
    /// `stop` call and resumes inside the `cont` call).
    pub fn pause_ns(&self) -> u64 {
        self.resumed_t.saturating_sub(self.stop_t)
    }

    /// The lower bound of the pause: `stop` returned to `cont` sent.
    pub fn pause_min_ns(&self) -> u64 {
        self.cont_t.saturating_sub(self.stopped_t)
    }
}

/// The fork's copy split (`x-bennu-cut`, `BENNU_COPY_PAR_MIN` and
/// `BENNU_COPY_THREADS` in qemu/migration/bennu.c): a cut of this many
/// bytes of index and pages or more is copied by [`COPY_THREADS`] threads.
pub const COPY_PAR_MIN: u64 = 16 << 20;
pub const COPY_THREADS: u64 = 4;

/// Every fused cut of `records` took the copy its size calls for; the
/// count of parallel copies. Records without `copy-threads` (no fused
/// cut) are skipped. Pure.
pub fn check_copy_threads(records: &[EpochRecord]) -> Result<u64, String> {
    let mut parallel = 0;
    for r in records {
        let (Some(threads), Some(pages)) = (r.copy_threads, r.pages) else {
            continue;
        };
        let bytes = pages * (8 + crate::delta::PAGE as u64);
        let want = if bytes >= COPY_PAR_MIN {
            COPY_THREADS
        } else {
            1
        };
        if threads != want {
            return Err(format!(
                "epoch {}: {pages} pages ({bytes} bytes) copied by {threads} thread(s), want {want}",
                r.epoch
            ));
        }
        parallel += u64::from(want > 1);
    }
    Ok(parallel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_ack_round_trip() {
        assert_eq!(parse_header(&header(7, 22_000_000)), Ok((7, 22_000_000)));
        assert!(parse_header("ckpt 7").is_err());
        assert!(parse_header("ckpt x 1\n").is_err());
        assert!(parse_header("stored 7\n").is_err());
        assert_eq!(check_ack(&ack(7), 7), Ok(()));
        let e = check_ack(&ack(6), 7).unwrap_err();
        assert!(e.contains("want 'stored 7'"), "{e}");
        assert!(check_ack("", 7).is_err());
    }

    #[test]
    fn copy_threads_follow_the_cut_size() {
        let cut = |epoch, pages, threads| EpochRecord {
            epoch,
            pages: Some(pages),
            copy_threads: threads,
            ..EpochRecord::default()
        };
        // 4096 pages of 4104 bytes: just over 16 MiB.
        let big = cut(1, 4096, Some(4));
        let small = cut(2, 4000, Some(1));
        assert_eq!(check_copy_threads(&[big.clone(), small.clone()]), Ok(1));
        assert_eq!(check_copy_threads(&[cut(3, 9, None)]), Ok(0));
        let e = check_copy_threads(&[small, cut(4, 4096, Some(1))]).unwrap_err();
        assert!(e.starts_with("epoch 4: 4096 pages"), "{e}");
        assert!(check_copy_threads(&[cut(5, 10, Some(4))]).is_err());
    }

    #[test]
    fn stored_names_carry_the_epoch() {
        assert_eq!(epoch_of_name(&stored_name(12)), Ok(12));
        assert!(epoch_of_name("ckpt-").is_err());
        assert!(epoch_of_name("staging").is_err());
    }

    #[test]
    fn ticks_skip_while_busy_and_never_repeat() {
        let p = Duration::from_millis(100);
        let ms = Duration::from_millis;
        // Free before the next tick: cut at it, nothing skipped.
        assert_eq!(next_tick(0, ms(30), p), (1, 0));
        // Exactly on a tick: cut at that tick.
        assert_eq!(next_tick(0, ms(100), p), (1, 0));
        // Busy past ticks 1 and 2: both skipped, cut at 3.
        assert_eq!(next_tick(0, ms(250), p), (3, 2));
        // Still within the last tick's slot: the next tick, never the same.
        assert_eq!(next_tick(3, ms(300), p), (4, 0));
        assert_eq!(next_tick(3, ms(290), p), (4, 0));
    }

    #[test]
    fn epoch_record_round_trips_and_times_the_pause() {
        let r = EpochRecord {
            epoch: 3,
            skipped: 1,
            stop_t: 100,
            stopped_t: 110,
            blocked_t: 120,
            migrate_t: 121,
            completed_t: 180,
            cont_t: 181,
            resumed_t: 190,
            bytes: 22_000_000,
            qemu_total_ms: 55,
            qemu_downtime_ms: 54,
            shipped_t: Some(250),
            acked_t: Some(260),
            released_t: 261,
            compare_t: Some(122),
            compared_t: Some(150),
            pages: Some(3),
            encoded_t: Some(200),
            dirty: Some(5),
            save_us: Some(4000),
            sync_us: Some(300),
            copy_us: Some(200),
            changed: Some(3),
            missed: Some(0),
            trigger: Some("output".into()),
            trigger_t: Some(95),
            held: Some(2),
            release_us: Some(80),
            dev_bytes: Some(77_000),
            enc_us: Some(900),
            enc_same: Some(1),
            chg_bytes: Some(300),
            cpu_us: Some(2500),
            pre_rounds: Some(4),
            pre_pages: Some(12),
            pre_bytes: Some(49_200),
            entry_t: Some(105),
            paused_t: Some(107),
            notified_t: Some(185),
            started_t: Some(186),
            cpusync_us: Some(1300),
            copy_threads: Some(4),
        };
        assert_eq!(EpochRecord::parse(r.line().trim_end()), Ok(r.clone()));
        assert_eq!((r.pause_ns(), r.pause_min_ns()), (90, 71));
        let planted = EpochRecord {
            shipped_t: None,
            acked_t: None,
            ..r.clone()
        };
        let back = EpochRecord::parse(&planted.line()).unwrap();
        assert_eq!((back.shipped_t, back.acked_t), (None, None));
        // A PoC-A line, written before the delta keys existed.
        let old = r.line().split(" compare-t").next().unwrap().to_string();
        let back = EpochRecord::parse(&old).unwrap();
        assert_eq!(
            (back.compare_t, back.pages, back.encoded_t),
            (None, None, None)
        );
        assert!(EpochRecord::parse("epoch 1 skipped").is_err());
        assert!(
            EpochRecord::parse("epoch 1")
                .unwrap_err()
                .contains("no 'skipped'")
        );
    }
}
