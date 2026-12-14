//! PoC-I (TASK-0078): the checkpoint stream as a log, read through
//! cursors.
//!
//! The log is a directory of the standby's committed records, one file
//! per epoch, `batch-<E>` (`receiver --archive DIR`): after the ACK of E
//! the receiver hard-links its redo record there, so the hot path pays
//! one link(2) and the log shares the bytes with the store until the
//! store drops its own name. A record is immutable, holds raw pages (an
//! encoded batch is decoded before its commit, so no xlz4 wire batch,
//! which is a delta against the standby's RAM, ever reaches the log) and
//! the whole device state. A consumer's cursor is an epoch: the hot
//! standby is the head, a delayed follower or an archive some epoch
//! behind it. The output commit is unchanged: replies are released on
//! the hot standby's ACK only, and the log is written after it.
//!
//! Restoring generation G folds a base and the consecutive records after
//! it up to G: the base is the newest keyframe `key-<K>` with K <= G, or
//! else the seed (the record with parent 0). The latest version of each
//! page wins, as in the squash of writes between cuts ([`squash_order`]);
//! the device state is G's own, the ROM blocks the base's. Compaction
//! writes that fold as the keyframe `key-G`: the record layout with
//! parent 0, every page any folded record carried, the base's blocks and
//! G's device state, and no held frames (those matter only to the hot
//! standby's promotion). Keyframes and records live in RAM (tmpfs) until
//! disks are in scope; nothing here deletes records (no retention yet).

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use bennu_harness::text::now_ns;
use bennu_wire::crc32c::crc32c;

use crate::delta::{self, Batch, Header};
use crate::rig::Result;

/// The order in which a fold applies its records' pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Oldest first, so the latest version of a page wins.
    NewestWins,
    /// Planted (`wrong-squash-order`): newest first, so a page keeps the
    /// version of the oldest record that carried it.
    PlantedOldestWins,
}

/// The positions in which a fold of `n` consecutive records applies
/// them. Pure.
pub fn squash_order(n: usize, order: Order) -> Vec<usize> {
    match order {
        Order::NewestWins => (0..n).collect(),
        Order::PlantedOldestWins => (0..n).rev().collect(),
    }
}

/// The chain restoring `headers.last()`: a base (parent 0) and then each
/// record's parent the epoch before it. Pure.
pub fn check_chain(headers: &[Header]) -> Result<()> {
    let first = headers.first().ok_or("archive: no records to fold")?;
    if first.parent != 0 {
        return Err(format!(
            "archive: record {} has parent {}, not a base",
            first.epoch, first.parent
        ));
    }
    for w in headers.windows(2) {
        if w[1].parent != w[0].epoch {
            return Err(format!(
                "archive: record {} has parent {}, the log holds {} before it (a gap)",
                w[1].epoch, w[1].parent, w[0].epoch
            ));
        }
    }
    Ok(())
}

/// Guest state folded from records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fold {
    /// The generation folded up to (the target's device state is set
    /// once its record was applied).
    pub target: u64,
    pub ram: Vec<u8>,
    /// Every page some folded record carried.
    pub pages: BTreeSet<u64>,
    pub blocks: Vec<u8>,
    pub dev: Vec<u8>,
}

impl Fold {
    /// All-zero RAM of `ram_len` bytes: generation 0, as the standby
    /// starts.
    pub fn new(target: u64, ram_len: usize) -> Fold {
        Fold {
            target,
            ram: vec![0; ram_len],
            pages: BTreeSet::new(),
            blocks: Vec::new(),
            dev: Vec::new(),
        }
    }

    /// Write `b`'s pages over the state; take its device state if it is
    /// the target's, its blocks if it has any (only a base does). Pure.
    pub fn apply(&mut self, b: &Batch) -> Result<()> {
        if b.header.dev != delta::Dev::Raw || b.header.enc != delta::Encoding::Raw {
            return Err(format!(
                "archive: record {} is not a committed record (dev {}, pages {})",
                b.header.epoch,
                b.header.dev.word(),
                b.header.enc
            ));
        }
        b.apply(&mut self.ram)?;
        self.pages.extend(&b.pages);
        if !b.blocks.is_empty() {
            self.blocks = b.blocks.to_vec();
        }
        if b.header.epoch == self.target {
            self.dev = b.blob.to_vec();
        }
        Ok(())
    }

    /// The keyframe record of this fold: its header and payload in the
    /// record layout, parent 0. Pure.
    pub fn keyframe(&self) -> Result<(Header, Vec<u8>)> {
        let pages: Vec<u64> = self.pages.iter().copied().collect();
        let (h, mut payload) = delta::encode(self.target, 0, &pages, &self.ram, &[]);
        payload.extend_from_slice(&self.blocks);
        payload.extend_from_slice(&self.dev);
        let h = Header {
            blocks: self.blocks.len() as u64,
            blob: self.dev.len() as u64,
            dev_crc: crc32c(&self.dev),
            ..h
        };
        let h = delta::seal(h, &payload)?;
        Ok((h, payload))
    }
}

/// File name of the keyframe of generation `epoch`.
pub fn key_name(epoch: u64) -> String {
    format!("key-{epoch}")
}

fn epoch_of_key_name(name: &str) -> Option<u64> {
    name.strip_prefix("key-")?.parse().ok()
}

/// What the log directory holds, epochs ascending.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    pub records: Vec<u64>,
    pub keys: Vec<u64>,
}

/// Scan the log directory `dir` (staging files and anything else are
/// ignored).
pub fn scan(dir: &Path) -> Result<Log> {
    let mut log = Log::default();
    for e in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(n) = delta::epoch_of_batch_name(name) {
            log.records.push(n);
        } else if let Some(n) = epoch_of_key_name(name) {
            log.keys.push(n);
        }
    }
    log.records.sort_unstable();
    log.keys.sort_unstable();
    Ok(log)
}

/// The files restoring generation `g`, in chain order: the newest
/// keyframe at or before `g` (none: start at the first record), then the
/// records after it up to `g`. Pure.
pub fn plan(log: &Log, g: u64) -> Result<Vec<String>> {
    let key = log.keys.iter().copied().filter(|&k| k <= g).max();
    let mut files: Vec<String> = key.map(key_name).into_iter().collect();
    files.extend(
        log.records
            .iter()
            .filter(|&&e| e > key.unwrap_or(0) && e <= g)
            .map(|&e| delta::batch_name(e)),
    );
    let reaches = key == Some(g) || log.records.contains(&g);
    if !reaches {
        return Err(format!(
            "archive: generation {g} is not in the log (records {}..{}, keys {:?})",
            log.records.first().unwrap_or(&0),
            log.records.last().unwrap_or(&0),
            log.keys
        ));
    }
    Ok(files)
}

pub fn read_header(path: &Path) -> Result<Header> {
    let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut line = String::new();
    BufReader::new(f)
        .read_line(&mut line)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Header::parse(&line).map_err(|e| format!("{}: {e}", path.display()))
}

/// A record (or keyframe) file: its header and payload.
fn read_record(path: &Path) -> Result<(Header, Vec<u8>)> {
    let mut r = BufReader::new(File::open(path).map_err(|e| format!("{}: {e}", path.display()))?);
    let mut line = String::new();
    r.read_line(&mut line)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let h = Header::parse(&line).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut payload = Vec::with_capacity(h.payload_len()?);
    r.read_to_end(&mut payload)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((h, payload))
}

/// A restore and what it cost.
#[derive(Debug)]
pub struct Restored {
    pub fold: Fold,
    /// The chain's files, base first.
    pub chain: Vec<String>,
    /// Bytes of the chain's files.
    pub bytes: u64,
    /// Read, checked and folded, ns.
    pub fold_ns: u64,
}

/// Fold generation `g` from the log `dir` ([`plan`]), RAM of `ram_len`
/// bytes. Records are read one at a time (a log can be many times RAM),
/// each checked by its CRC before its pages are applied.
pub fn restore(dir: &Path, g: u64, ram_len: usize, order: Order) -> Result<Restored> {
    let t0 = now_ns();
    let chain = plan(&scan(dir)?, g)?;
    let paths: Vec<PathBuf> = chain.iter().map(|f| dir.join(f)).collect();
    let headers = paths
        .iter()
        .map(|p| read_header(p))
        .collect::<Result<Vec<_>>>()?;
    check_chain(&headers)?;
    let mut fold = Fold::new(g, ram_len);
    let mut bytes = 0u64;
    for i in squash_order(paths.len(), order) {
        let (h, payload) = read_record(&paths[i])?;
        bytes += (h.line().len() + payload.len()) as u64;
        let b = delta::decode(&h, &payload).map_err(|e| format!("{}: {e}", chain[i]))?;
        fold.apply(&b)?;
    }
    if fold.dev.is_empty() {
        return Err(format!("archive: generation {g}: no device state folded"));
    }
    Ok(Restored {
        fold,
        chain,
        bytes,
        fold_ns: now_ns() - t0,
    })
}

/// Compaction: [`restore`] generation `g` and write it as the keyframe
/// `key-g` (staging file, rename). Returns the restore, the keyframe's
/// path and bytes, and the ns spent encoding and writing it.
pub fn compact(
    dir: &Path,
    g: u64,
    ram_len: usize,
    order: Order,
) -> Result<(Restored, PathBuf, u64, u64)> {
    let r = restore(dir, g, ram_len, order)?;
    let t0 = now_ns();
    let (h, payload) = r.fold.keyframe()?;
    let path = dir.join(key_name(g));
    let staging = dir.join(format!("{}.staging", key_name(g)));
    let line = h.line();
    let mut bytes = Vec::with_capacity(line.len() + payload.len());
    bytes.extend_from_slice(line.as_bytes());
    bytes.extend_from_slice(&payload);
    fs::write(&staging, &bytes).map_err(|e| format!("{}: {e}", staging.display()))?;
    fs::rename(&staging, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((r, path, bytes.len() as u64, now_ns() - t0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::PAGE;

    fn page(v: u8) -> Vec<u8> {
        vec![v; PAGE]
    }

    /// A committed-record-shaped batch of `pages` (index, value) and a
    /// device state.
    fn record(epoch: u64, parent: u64, pages: &[(u64, u8)], dev: &[u8]) -> (Header, Vec<u8>) {
        let mut ram = vec![0u8; 8 * PAGE];
        for &(p, v) in pages {
            ram[p as usize * PAGE..][..PAGE].copy_from_slice(&page(v));
        }
        let idx: Vec<u64> = pages.iter().map(|p| p.0).collect();
        delta::encode(epoch, parent, &idx, &ram, dev)
    }

    fn fold(records: &[(Header, Vec<u8>)], order: Order) -> Fold {
        let target = records.last().unwrap().0.epoch;
        let mut f = Fold::new(target, 8 * PAGE);
        for i in squash_order(records.len(), order) {
            let (h, p) = &records[i];
            f.apply(&delta::decode(h, p).unwrap()).unwrap();
        }
        f
    }

    fn chain() -> Vec<(Header, Vec<u8>)> {
        vec![
            record(1, 0, &[(0, 1), (1, 1), (2, 1)], b"d1"),
            record(2, 1, &[(1, 2)], b"d2"),
            record(3, 2, &[(1, 3), (2, 3)], b"d3"),
        ]
    }

    /// The latest version of each page wins; the device state is the
    /// target's; a page no record carried stays zero.
    #[test]
    fn a_fold_keeps_the_newest_version_of_each_page() {
        let f = fold(&chain(), Order::NewestWins);
        let at = |p: usize| f.ram[p * PAGE];
        assert_eq!([at(0), at(1), at(2), at(3)], [1, 3, 3, 0]);
        assert_eq!(f.dev, b"d3");
        assert_eq!(f.pages.iter().copied().collect::<Vec<_>>(), [0, 1, 2]);
    }

    /// The plant keeps the oldest version: pages 1 and 2 (written again
    /// later) differ from the honest fold, page 0 (written once) does not.
    #[test]
    fn the_planted_order_keeps_the_oldest_version() {
        let (good, bad) = (
            fold(&chain(), Order::NewestWins),
            fold(&chain(), Order::PlantedOldestWins),
        );
        let differ: Vec<usize> = (0..8)
            .filter(|&p| good.ram[p * PAGE..][..PAGE] != bad.ram[p * PAGE..][..PAGE])
            .collect();
        assert_eq!(differ, [1, 2]);
        assert_eq!(bad.ram[PAGE], 1);
        assert_eq!(bad.dev, good.dev);
    }

    /// A keyframe folds like the chain it replaces, and a later record
    /// applies on top of it as on the chain.
    #[test]
    fn a_keyframe_stands_in_for_its_chain() {
        let c = chain();
        let (kh, kp) = fold(&c[..2], Order::NewestWins).keyframe().unwrap();
        assert_eq!((kh.epoch, kh.parent), (2, 0));
        let via_key = fold(&[(kh, kp), c[2].clone()], Order::NewestWins);
        let direct = fold(&c, Order::NewestWins);
        assert_eq!(via_key.ram, direct.ram);
        assert_eq!(via_key.dev, direct.dev);
    }

    #[test]
    fn a_gap_or_a_missing_base_is_refused() {
        let c = chain();
        let hs: Vec<Header> = c.iter().map(|r| r.0.clone()).collect();
        check_chain(&hs).unwrap();
        let e = check_chain(&[hs[0].clone(), hs[2].clone()]).unwrap_err();
        assert!(e.contains("record 3 has parent 2"), "{e}");
        let e = check_chain(&hs[1..]).unwrap_err();
        assert!(e.contains("not a base"), "{e}");
    }

    #[test]
    fn a_plan_starts_at_the_newest_keyframe_at_or_before_g() {
        let log = Log {
            records: (1..=6).collect(),
            keys: vec![3],
        };
        assert_eq!(plan(&log, 2).unwrap(), ["batch-1", "batch-2"]);
        assert_eq!(plan(&log, 3).unwrap(), ["key-3"]);
        assert_eq!(plan(&log, 5).unwrap(), ["key-3", "batch-4", "batch-5"]);
        assert!(plan(&log, 7).unwrap_err().contains("not in the log"));
    }
}
