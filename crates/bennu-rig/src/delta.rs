//! PoC-A2 delta checkpoints, pure part (PRD core principle: remember what
//! changed, read its value at the cut). Both QEMUs keep guest RAM in a
//! shared `memory-backend-file`; the supervisor keeps a shadow of the RAM
//! the standby holds and, at each cut, finds the pages of the live RAM
//! that differ from it ([`sync_changed`]). Writes between cuts are never
//! recorded: a page written twice is one page with its final value.
//!
//! The IO is in `supervisor.rs` (primary) and `receiver.rs` (standby).
//!
//! Lineage on the link (TASK-0143, PRD invariant 6): a supervisor that
//! serves under a witness term opens the connection with a hello, before
//! any seed or batch; the receiver judges it against the term it knows
//! ([`judge_hello`]) and answers, and only then reads on:
//!
//! ```text
//! -> hello <term>\n
//! <- hello <term>\n | refused <reason>\n
//! ```
//!
//! Batch on the replication link, one at a time:
//!
//! ```text
//! -> batch <epoch> <parent> <pages> <blocks-bytes> <blob-bytes> <crc32c> <dev> <dev-crc32c> <frames-bytes>[ <enc> <enc-bytes> <raw-crc32c>]\n
//!    <pages> x u64 LE page index (ascending)
//!    <pages> x 4096 bytes of page data, same order; or, with <enc>
//!                   (PoC-H: zlz4 or xlz4; never written for raw),
//!                   <enc-bytes> bytes of encoded page data
//!                   (`bennu_pagecodec`)
//!    <blocks-bytes> bytes of non-shared RAM blocks (PoC-C: the seed, and a
//!                   cut after a guest reset rewrote them; per block u32 LE
//!                   name length, name, u64 LE length, contents)
//!    <frames-bytes> bytes of the guest frames the gate held for this epoch
//!                   (PoC-J, `--frames`; else 0): per frame u32 LE length,
//!                   frame ([`frames`])
//!    <blob-bytes> bytes of QEMU device state (migration stream, RAM
//!                 skipped): whole (<dev> raw), or a delta against the
//!                 parent's device state (<dev> xor, `devdelta.rs`)
//! <- committed <epoch>\n  once the standby holds the whole batch,
//!                         checked, as a committed redo record (it applies
//!                         the pages to its RAM file after this)
//! ```
//!
//! PoC-F, pre-ship rounds: between two batches, pages of the filling epoch
//! that stayed clean for some rounds may go ahead of its batch, never
//! acknowledged on their own:
//!
//! ```text
//! -> preship <epoch> <pages> <crc32c>\n
//!    <pages> x u64 LE page index (ascending)
//!    <pages> x 4096 bytes of page data, same order (raw)
//! ```
//!
//! The standby stages them for `<epoch>`, outside its RAM file and its
//! committed records, and folds them under that epoch's batch when it
//! commits it ([`merge_staged`]: a page the batch also carries takes the
//! batch's version, which is newer). A promotion before that commit
//! discards them, so a pre-shipped page never reaches the RAM file
//! before the commit of its epoch.
//!
//! Live seed (TASK-0127): before the first batch, passes over RAM taken
//! while the guest runs, in the same layout, as many messages per pass
//! as it takes (`seed <pass> <pages> <crc32c>`). The standby writes them
//! straight into its RAM file, which holds no generation yet, and refuses
//! one once it committed a batch. The first batch then carries what the
//! last pass left dirty, without skipping zero pages.
//!
//! The CRC-32C covers everything after the header line; `<dev-crc32c>`
//! covers the whole device state (rebuilt from a delta), and
//! `<raw-crc32c>` the raw batch an encoded one decodes to, so a page
//! decoded against a base the standby does not hold is refused before
//! the ack, not committed. The receiver
//! refuses a batch whose parent is not the generation it holds. A
//! committed record (the standby's `batch-<E>` file) is self-contained:
//! the same layout with the whole device state (`raw`) and raw pages: an
//! encoded batch is decoded against the standby's RAM file before the
//! commit ([`decode_pages`]), so redo stays an idempotent page copy.

use std::fmt::Write as _;
use std::thread;

pub use bennu_pagecodec::{Encoding, Stats as EncStats};
use bennu_wire::crc32c::{Crc32c, crc32c};

/// Guest page size; the unit of comparison and of transfer.
pub const PAGE: usize = 4096;

/// The pages of `live` that differ from `shadow`, ascending, each copied
/// into `shadow` (which then equals `live`). Compared by `threads`
/// threads over contiguous ranges. Both must have the same length, a
/// multiple of [`PAGE`].
pub fn sync_changed(live: &[u8], shadow: &mut [u8], threads: usize) -> Vec<u64> {
    assert_eq!(live.len(), shadow.len(), "live and shadow RAM sizes");
    assert!(live.len().is_multiple_of(PAGE), "RAM is whole pages");
    let pages = live.len() / PAGE;
    let per = pages.div_ceil(threads.max(1)).max(1);
    thread::scope(|s| {
        let workers: Vec<_> = shadow
            .chunks_mut(per * PAGE)
            .zip(live.chunks(per * PAGE))
            .enumerate()
            .map(|(i, (sh, lv))| s.spawn(move || sync_range(lv, sh, (i * per) as u64)))
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("compare thread panicked"))
            .collect()
    })
}

/// The pages of `live` that differ from `shadow`, ascending, leaving both
/// alone (PoC-C's cross-check: its shadow models the standby and moves
/// only by applying a sealed batch). Same contract as [`sync_changed`].
pub fn changed(live: &[u8], shadow: &[u8], threads: usize) -> Vec<u64> {
    assert_eq!(live.len(), shadow.len(), "live and shadow RAM sizes");
    assert!(live.len().is_multiple_of(PAGE), "RAM is whole pages");
    let pages = live.len() / PAGE;
    let per = pages.div_ceil(threads.max(1)).max(1);
    thread::scope(|s| {
        let workers: Vec<_> = shadow
            .chunks(per * PAGE)
            .zip(live.chunks(per * PAGE))
            .enumerate()
            .map(|(i, (sh, lv))| {
                s.spawn(move || {
                    let first = (i * per) as u64;
                    lv.as_chunks::<PAGE>()
                        .0
                        .iter()
                        .zip(sh.as_chunks::<PAGE>().0)
                        .enumerate()
                        .filter(|(_, (a, b))| a != b)
                        .map(|(j, _)| first + j as u64)
                        .collect::<Vec<u64>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("compare thread panicked"))
            .collect()
    })
}

fn sync_range(live: &[u8], shadow: &mut [u8], first: u64) -> Vec<u64> {
    let mut out = Vec::new();
    for (i, (lv, sh)) in live
        .as_chunks::<PAGE>()
        .0
        .iter()
        .zip(shadow.as_chunks_mut::<PAGE>().0.iter_mut())
        .enumerate()
    {
        if lv != sh {
            sh.copy_from_slice(lv);
            out.push(first + i as u64);
        }
    }
    out
}

/// How a batch carries its device state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dev {
    /// The whole stream.
    Raw,
    /// A delta against the parent's device state (`devdelta.rs`).
    Xor,
}

impl Dev {
    pub fn word(self) -> &'static str {
        match self {
            Dev::Raw => "raw",
            Dev::Xor => "xor",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub epoch: u64,
    /// The generation the batch applies to (0: the empty, all-zero RAM the
    /// standby starts with).
    pub parent: u64,
    pub pages: u64,
    /// Bytes of non-shared RAM blocks (ROMs): the PoC-C seed's, and a cut's
    /// after a guest reset rewrote them.
    pub blocks: u64,
    /// Bytes of the device-state section as carried (a delta is shorter).
    pub blob: u64,
    pub crc: u32,
    pub dev: Dev,
    /// CRC-32C of the whole device state.
    pub dev_crc: u32,
    /// Bytes of the held-frames section, between the blocks and the
    /// device state (PoC-J; 0 otherwise).
    pub frames: u64,
    /// PoC-H: how the page data is carried, and its bytes when encoded
    /// (0 for raw, whose length follows from `pages`).
    pub enc: Encoding,
    pub enc_bytes: u64,
    /// PoC-H: the CRC-32C of the raw batch this encoded one decodes to
    /// (the `crc` of its raw header); 0 for raw.
    pub raw_crc: u32,
}

impl Header {
    pub fn line(&self) -> String {
        // Raw keeps today's header, byte for byte.
        let enc = match self.enc {
            Encoding::Raw => String::new(),
            e => format!(" {e} {} {:08x}", self.enc_bytes, self.raw_crc),
        };
        format!(
            "batch {} {} {} {} {} {:08x} {} {:08x} {}{enc}\n",
            self.epoch,
            self.parent,
            self.pages,
            self.blocks,
            self.blob,
            self.crc,
            self.dev.word(),
            self.dev_crc,
            self.frames
        )
    }

    pub fn parse(line: &str) -> Result<Header, String> {
        let bad = || {
            format!(
                "batch header: want 'batch <epoch> <parent> <pages> <blocks-bytes> <blob-bytes> \
                 <crc32c> <raw|xor> <dev-crc32c> <frames-bytes> [<zlz4|xlz4> <enc-bytes> \
                 <raw-crc32c>]', \
                 got '{}'",
                line.trim_end()
            )
        };
        let w: Vec<&str> = line.trim_end_matches('\n').split(' ').collect();
        let (["batch", e, p, n, k, b, c, d, dc, f], tail) = (w.split_first_chunk::<10>())
            .map(|(h, t)| (*h, t))
            .ok_or_else(bad)?
        else {
            return Err(bad());
        };
        let num = |s: &str| s.parse::<u64>().map_err(|_| bad());
        let hex = |s: &str| u32::from_str_radix(s, 16).map_err(|_| bad());
        let (enc, enc_bytes, raw_crc) = match tail {
            [] => (Encoding::Raw, 0, 0),
            [x, l, rc] => match Encoding::parse(x) {
                Ok(Encoding::Raw) | Err(_) => return Err(bad()),
                Ok(x) => (x, num(l)?, hex(rc)?),
            },
            _ => return Err(bad()),
        };
        Ok(Header {
            epoch: num(e)?,
            parent: num(p)?,
            pages: num(n)?,
            blocks: num(k)?,
            blob: num(b)?,
            crc: hex(c)?,
            dev: match d {
                "raw" => Dev::Raw,
                "xor" => Dev::Xor,
                _ => return Err(bad()),
            },
            dev_crc: hex(dc)?,
            frames: num(f)?,
            enc,
            enc_bytes,
            raw_crc,
        })
    }

    /// Bytes of the page-data section as carried.
    pub fn data_len(&self) -> Result<usize, String> {
        let n = match self.enc {
            Encoding::Raw => self.pages.checked_mul(PAGE as u64),
            _ => Some(self.enc_bytes),
        };
        n.and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("batch {}: page data length overflows", self.epoch))
    }

    /// Bytes after the header line.
    pub fn payload_len(&self) -> Result<usize, String> {
        let n = usize::try_from(self.pages).map_err(|e| e.to_string())?;
        let b = usize::try_from(self.blob).map_err(|e| e.to_string())?;
        let k = usize::try_from(self.blocks).map_err(|e| e.to_string())?;
        let f = usize::try_from(self.frames).map_err(|e| e.to_string())?;
        n.checked_mul(8)
            .and_then(|x| x.checked_add(self.data_len().ok()?))
            .and_then(|x| x.checked_add(k))
            .and_then(|x| x.checked_add(f))
            .and_then(|x| x.checked_add(b))
            .ok_or_else(|| format!("batch {}: payload length overflows", self.epoch))
    }

    /// Bytes before the device-state section.
    fn blob_at(&self) -> Result<usize, String> {
        let b = usize::try_from(self.blob).map_err(|e| e.to_string())?;
        Ok(self.payload_len()? - b)
    }
}

/// The payload of a batch (everything after the header line) of `pages`
/// read from `ram` (the shadow, holding the values at the cut) and the
/// device-state `blob` (raw), with its header.
pub fn encode(
    epoch: u64,
    parent: u64,
    pages: &[u64],
    ram: &[u8],
    blob: &[u8],
) -> (Header, Vec<u8>) {
    let mut payload = Vec::with_capacity(pages.len() * (8 + PAGE) + blob.len());
    for p in pages {
        payload.extend_from_slice(&p.to_le_bytes());
    }
    for &p in pages {
        let o = p as usize * PAGE;
        payload.extend_from_slice(&ram[o..o + PAGE]);
    }
    payload.extend_from_slice(blob);
    let h = Header {
        epoch,
        parent,
        pages: pages.len() as u64,
        blocks: 0,
        blob: blob.len() as u64,
        crc: crc32c(&payload),
        dev: Dev::Raw,
        dev_crc: crc32c(blob),
        frames: 0,
        enc: Encoding::Raw,
        enc_bytes: 0,
        raw_crc: 0,
    };
    (h, payload)
}

/// PoC-C: seal a payload laid out as [`encode`]'s (indices, pages,
/// non-shared blocks, device-state section), given its header without the
/// CRC: the counts QEMU replied with and the device-state encoding. The
/// length must add up; returns the header with the payload's CRC.
pub fn seal(mut h: Header, payload: &[u8]) -> Result<Header, String> {
    let want = h.payload_len()?;
    if payload.len() != want {
        return Err(format!(
            "cut {}: the payload is {} bytes, {} pages, {} bytes of blocks and {} bytes of \
             device state make {want}",
            h.epoch,
            payload.len(),
            h.pages,
            h.blocks,
            h.blob
        ));
    }
    h.crc = crc32c(payload);
    Ok(h)
}

/// PoC-C cross-check: the pages that changed since the standby's
/// generation (`changed`, from [`sync_changed`]) but are not in the batch
/// (`shipped`): each one a write the dirty tracking missed. Both
/// ascending. Pure.
pub fn missed(changed: &[u64], shipped: &[u64]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut s = shipped.iter().peekable();
    for &c in changed {
        while s.next_if(|&&x| x < c).is_some() {}
        if s.peek() != Some(&&c) {
            out.push(c);
        }
    }
    out
}

/// The highest page where `live` and `shadow` differ, without changing
/// either (a planted bug picks it before the cut).
pub fn highest_changed(live: &[u8], shadow: &[u8]) -> Option<u64> {
    let l = live.as_chunks::<PAGE>().0;
    let s = shadow.as_chunks::<PAGE>().0;
    (0..l.len().min(s.len()))
        .rev()
        .find(|&i| l[i] != s[i])
        .map(|i| i as u64)
}

/// A batch checked against its header: lengths, ascending pages, and (by
/// [`decode`]) the CRC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch<'a> {
    pub header: Header,
    pub pages: Vec<u64>,
    /// Page data, `PAGE` bytes per entry of `pages`.
    pub data: &'a [u8],
    /// The non-shared RAM blocks section (empty but in a PoC-C seed or a
    /// cut after a guest reset).
    pub blocks: &'a [u8],
    /// The held-frames section ([`frames`]; empty but in PoC-J).
    pub frames: &'a [u8],
    /// The device-state section as carried (see [`Header::dev`]).
    pub blob: &'a [u8],
}

/// [`layout`] after checking the payload's CRC.
pub fn decode<'a>(header: &Header, payload: &'a [u8]) -> Result<Batch<'a>, String> {
    decode_keeping_prefix(header, payload).map(|(b, _)| b)
}

/// [`decode`], also returning the CRC state over everything before the
/// device-state section, so a receiver that rebuilds that section can
/// checksum its record without a second pass over the pages.
pub fn decode_keeping_prefix<'a>(
    header: &Header,
    payload: &'a [u8],
) -> Result<(Batch<'a>, Crc32c), String> {
    let b = layout(header, payload)?;
    let mut prefix = Crc32c::new();
    prefix.update(&payload[..header.blob_at()?]);
    let mut c = prefix;
    c.update(b.blob);
    let crc = c.finish();
    if crc != header.crc {
        return Err(format!(
            "batch {}: crc32c {crc:08x}, the header says {:08x}",
            header.epoch, header.crc
        ));
    }
    Ok((b, prefix))
}

/// The sections of a payload whose length matches its header, pages
/// strictly ascending; the CRC is not checked (the sender's own payload).
pub fn layout<'a>(header: &Header, payload: &'a [u8]) -> Result<Batch<'a>, String> {
    let want = header.payload_len()?;
    if payload.len() != want {
        return Err(format!(
            "batch {}: payload is {} bytes, the header says {want}",
            header.epoch,
            payload.len()
        ));
    }
    let n = header.pages as usize;
    let (idx, rest) = payload.split_at(n * 8);
    let (data, rest) = rest.split_at(header.data_len()?);
    let (blocks, rest) = rest.split_at(header.blocks as usize);
    let (frames, blob) = rest.split_at(header.frames as usize);
    let pages: Vec<u64> = idx
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| u64::from_le_bytes(*b))
        .collect();
    if !pages.is_sorted_by(|a, b| a < b) {
        return Err(format!(
            "batch {}: page indices not strictly ascending",
            header.epoch
        ));
    }
    Ok(Batch {
        header: header.clone(),
        pages,
        data,
        blocks,
        frames,
        blob,
    })
}

/// The frames of a held-frames section: per frame a u32 LE length and the
/// frame, in the order the guest sent them. Pure.
pub fn frames(section: &[u8]) -> Result<Vec<&[u8]>, String> {
    let mut out = Vec::new();
    let mut rest = section;
    while !rest.is_empty() {
        let (len, tail) = rest
            .split_first_chunk::<4>()
            .ok_or_else(|| format!("held frames: {} stray byte(s) at the end", rest.len()))?;
        let len = u32::from_le_bytes(*len) as usize;
        if tail.len() < len {
            return Err(format!(
                "held frames: a frame of {len} bytes, {} left",
                tail.len()
            ));
        }
        let (frame, tail) = tail.split_at(len);
        out.push(frame);
        rest = tail;
    }
    Ok(out)
}

impl Batch<'_> {
    /// `(byte offset in the RAM file, page data)` of every page; raw pages
    /// only.
    pub fn writes(&self) -> impl Iterator<Item = (u64, &[u8])> {
        assert_eq!(
            self.header.enc,
            Encoding::Raw,
            "batch {}: writes of encoded page data (decode_pages first)",
            self.header.epoch
        );
        self.pages
            .iter()
            .zip(self.data.as_chunks::<PAGE>().0)
            .map(|(&p, d)| (p * PAGE as u64, d.as_slice()))
    }

    /// Apply to RAM held in memory (tests and the oracle); the receiver
    /// writes the same pages to its file.
    pub fn apply(&self, ram: &mut [u8]) -> Result<(), String> {
        let len = ram.len();
        for (off, d) in self.writes() {
            let o = usize::try_from(off).map_err(|e| e.to_string())?;
            ram.get_mut(o..o + PAGE)
                .ok_or_else(|| {
                    format!(
                        "batch {}: page at {off:#x} is past the end of RAM ({:#x})",
                        self.header.epoch, len
                    )
                })?
                .copy_from_slice(d);
        }
        Ok(())
    }
}

/// PoC-H, sender: the batch of a raw `header` and `payload` with its page
/// data encoded as `enc` (`raw`: the same bytes). `base(p)` is the version
/// of page index `p` the receiver holds (asked for under `xlz4`, and for
/// the changed-bytes count when `count_changed`). Returns the sealed
/// header, the payload and what the encoder did. Pure.
pub fn encode_pages<'b>(
    header: &Header,
    payload: &[u8],
    enc: Encoding,
    mut base: impl FnMut(u64) -> &'b [u8],
    count_changed: bool,
) -> Result<(Header, Vec<u8>, EncStats), String> {
    if header.enc != Encoding::Raw {
        return Err(format!("batch {}: encoding pages twice", header.epoch));
    }
    let b = layout(header, payload)?;
    let idx = header.pages as usize * 8;
    let mut out = Vec::with_capacity(payload.len());
    out.extend_from_slice(&payload[..idx]);
    let pages = &b.pages;
    let st = bennu_pagecodec::encode(enc, b.data, |i| base(pages[i]), count_changed, &mut out);
    let enc_bytes = (out.len() - idx) as u64;
    out.extend_from_slice(&payload[idx + b.data.len()..]);
    let h = seal(
        Header {
            enc,
            enc_bytes: if enc == Encoding::Raw { 0 } else { enc_bytes },
            raw_crc: if enc == Encoding::Raw { 0 } else { header.crc },
            ..header.clone()
        },
        &out,
    )?;
    Ok((h, out, st))
}

/// PoC-H, receiver: the raw batch of an encoded one whose CRC was checked
/// ([`decode`]). `base(p, buf)` fills `buf` with page index `p` as the
/// receiver holds it (its parent generation); asked under `xlz4` only.
pub fn decode_pages(
    header: &Header,
    payload: &[u8],
    mut base: impl FnMut(u64, &mut [u8; PAGE]) -> Result<(), String>,
) -> Result<(Header, Vec<u8>), String> {
    let b = layout(header, payload)?;
    let idx = header.pages as usize * 8;
    let mut out = Vec::with_capacity(idx + b.pages.len() * PAGE + payload.len() - idx);
    out.extend_from_slice(&payload[..idx]);
    let pages = &b.pages;
    bennu_pagecodec::decode(
        header.enc,
        b.data,
        pages.len(),
        |i, buf| base(pages[i], buf),
        &mut out,
    )
    .map_err(|e| format!("batch {}: {e}", header.epoch))?;
    out.extend_from_slice(&payload[idx + b.data.len()..]);
    let h = seal(
        Header {
            enc: Encoding::Raw,
            enc_bytes: 0,
            raw_crc: 0,
            ..header.clone()
        },
        &out,
    )?;
    // The page CRC: a delta against a base the standby does not hold
    // decodes silently to a wrong page, and later deltas build on it.
    if h.crc != header.raw_crc {
        return Err(format!(
            "batch {}: pages decoded ({}) against parent {}: crc32c {:08x}, the header says \
             {:08x}",
            header.epoch, header.enc, header.parent, h.crc, header.raw_crc
        ));
    }
    Ok((h, out))
}

/// A message of loose pages, outside any batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loose {
    /// PoC-F: pages of the filling epoch, staged until its batch commits.
    Preship,
    /// Live seed (TASK-0127): a pass before the first batch, written
    /// straight into the standby's RAM file, which holds no generation
    /// yet.
    Seed,
}

impl Loose {
    pub fn word(self) -> &'static str {
        match self {
            Loose::Preship => "preship",
            Loose::Seed => "seed",
        }
    }
}

/// The header of a loose-pages message: PoC-F's pre-ship or a live seed
/// pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preship {
    pub kind: Loose,
    /// Pre-ship: the filling epoch, the batch these pages are folded
    /// into. Seed: the pass, from 1.
    pub epoch: u64,
    pub pages: u64,
    pub crc: u32,
}

impl Preship {
    pub fn line(&self) -> String {
        format!(
            "{} {} {} {:08x}\n",
            self.kind.word(),
            self.epoch,
            self.pages,
            self.crc
        )
    }

    /// `None` for a line that is not a loose-pages header (a batch's).
    pub fn parse(line: &str) -> Option<Result<Preship, String>> {
        let (kind, rest) = [Loose::Preship, Loose::Seed]
            .into_iter()
            .find_map(|k| Some((k, line.strip_prefix(k.word())?.strip_prefix(' ')?)))?;
        let bad = || {
            format!(
                "{} header: want '{} <n> <pages> <crc32c>', got '{}'",
                kind.word(),
                kind.word(),
                line.trim_end()
            )
        };
        let w: Vec<&str> = rest.trim_end_matches('\n').split(' ').collect();
        let [e, n, c] = w[..] else {
            return Some(Err(bad()));
        };
        Some((|| {
            Ok(Preship {
                kind,
                epoch: e.parse().map_err(|_| bad())?,
                pages: n.parse().map_err(|_| bad())?,
                crc: u32::from_str_radix(c, 16).map_err(|_| bad())?,
            })
        })())
    }

    pub fn payload_len(&self) -> Result<usize, String> {
        usize::try_from(self.pages)
            .ok()
            .and_then(|n| n.checked_mul(8 + PAGE))
            .ok_or_else(|| format!("preship {}: payload length overflows", self.epoch))
    }
}

/// PoC-F, sender: a pre-ship message of `pages` (ascending) of the
/// filling `epoch`, read from `ram`. Pure.
pub fn encode_preship(epoch: u64, pages: &[u64], ram: &[u8]) -> (Preship, Vec<u8>) {
    encode_loose(Loose::Preship, epoch, pages, ram)
}

/// Sender: a loose-pages message of `pages` (ascending), read from `ram`.
/// Pure.
pub fn encode_loose(kind: Loose, epoch: u64, pages: &[u64], ram: &[u8]) -> (Preship, Vec<u8>) {
    let mut payload = Vec::with_capacity(pages.len() * (8 + PAGE));
    for p in pages {
        payload.extend_from_slice(&p.to_le_bytes());
    }
    for &p in pages {
        let o = p as usize * PAGE;
        payload.extend_from_slice(&ram[o..o + PAGE]);
    }
    let h = Preship {
        kind,
        epoch,
        pages: pages.len() as u64,
        crc: crc32c(&payload),
    };
    (h, payload)
}

/// PoC-F, receiver: the `(page, data)` of a pre-ship payload, checked
/// against its header (length, CRC, ascending pages). Pure.
pub fn decode_preship<'a>(h: &Preship, payload: &'a [u8]) -> Result<Vec<(u64, &'a [u8])>, String> {
    if payload.len() != h.payload_len()? {
        return Err(format!(
            "preship {}: payload is {} bytes, the header says {}",
            h.epoch,
            payload.len(),
            h.payload_len()?
        ));
    }
    let crc = crc32c(payload);
    if crc != h.crc {
        return Err(format!(
            "preship {}: crc32c {crc:08x}, the header says {:08x}",
            h.epoch, h.crc
        ));
    }
    let (idx, data) = payload.split_at(h.pages as usize * 8);
    let pages: Vec<u64> = idx
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| u64::from_le_bytes(*b))
        .collect();
    if !pages.is_sorted_by(|a, b| a < b) {
        return Err(format!(
            "preship {}: page indices not strictly ascending",
            h.epoch
        ));
    }
    Ok(pages
        .into_iter()
        .zip(data.as_chunks::<PAGE>().0.iter().map(|d| d.as_slice()))
        .collect())
}

/// PoC-F, receiver: the raw batch `h`/`payload` (CRC checked) with the
/// pages `staged` for its epoch folded in, as one batch: the union of
/// pages, ascending, the batch's version where both have one; blocks,
/// frames and device state as they were; resealed. Pure.
pub fn merge_staged(
    h: &Header,
    payload: &[u8],
    staged: &std::collections::BTreeMap<u64, Vec<u8>>,
) -> Result<(Header, Vec<u8>), String> {
    if h.enc != Encoding::Raw {
        return Err(format!(
            "batch {}: merging staged pages into encoded pages",
            h.epoch
        ));
    }
    let b = layout(h, payload)?;
    let mut pages: std::collections::BTreeMap<u64, &[u8]> =
        staged.iter().map(|(&p, d)| (p, d.as_slice())).collect();
    for (&p, d) in b.pages.iter().zip(b.data.as_chunks::<PAGE>().0) {
        pages.insert(p, d.as_slice());
    }
    let rest = &payload[b.pages.len() * (8 + PAGE)..];
    let mut out = Vec::with_capacity(pages.len() * (8 + PAGE) + rest.len());
    for p in pages.keys() {
        out.extend_from_slice(&p.to_le_bytes());
    }
    for d in pages.values() {
        if d.len() != PAGE {
            return Err(format!(
                "batch {}: a staged page of {} bytes",
                h.epoch,
                d.len()
            ));
        }
        out.extend_from_slice(d);
    }
    out.extend_from_slice(rest);
    let merged = seal(
        Header {
            pages: pages.len() as u64,
            ..h.clone()
        },
        &out,
    )?;
    Ok((merged, out))
}

/// The receiver's acknowledgement: the batch of `epoch` is committed.
pub fn ack(epoch: u64) -> String {
    format!("committed {epoch}\n")
}

pub fn check_ack(line: &str, epoch: u64) -> Result<(), String> {
    if line.trim_end_matches('\n') == ack(epoch).trim_end() {
        Ok(())
    } else {
        Err(format!(
            "batch ack: want 'committed {epoch}', got '{}'",
            line.trim_end()
        ))
    }
}

/// The supervisor's hello: the witness term it serves under.
pub fn hello(term: u64) -> String {
    format!("hello {term}\n")
}

/// The term of a hello line; `None` if the line is not one. Pure.
pub fn parse_hello(line: &str) -> Option<Result<u64, String>> {
    let t = line.trim_end().strip_prefix("hello ")?;
    Some(t.parse().map_err(|e| format!("hello term '{t}': {e}")))
}

/// What a refusal of a sender of a later term starts with.
pub const STALE_STANDBY: &str = "stale-term standby";

/// A receiver that knows term `mine` (`None`: none, it takes any) judges
/// a sender's hello carrying `theirs`. Pure. Equal terms only: an older
/// sender lost the lease (a fenced old primary); a newer one served on
/// past this standby (it went sole holder, PRD decision 15), so this
/// standby's generation predates output already released and must be
/// seeded again, not continued.
/// Refused: `Err((behind, why))`, `behind` when the sender is of the later
/// term (this standby must be seeded again).
pub fn judge_hello(mine: Option<u64>, theirs: u64) -> Result<u64, (bool, String)> {
    match mine {
        None => Ok(theirs),
        Some(m) if theirs == m => Ok(m),
        Some(m) if theirs < m => Err((false, format!("stale-term sender {theirs}, receiver {m}"))),
        Some(m) => Err((
            true,
            format!("{STALE_STANDBY} {m}, sender {theirs}: resync needed"),
        )),
    }
}

/// The supervisor reads the receiver's answer to its hello of `term`:
/// anything but the same term back is a refusal. Pure.
pub fn check_hello_reply(line: &str, term: u64) -> Result<(), String> {
    match parse_hello(line) {
        Some(Ok(t)) if t == term => Ok(()),
        _ => Err(format!(
            "hello {term}: the receiver answered '{}'",
            line.trim_end()
        )),
    }
}

/// File name of a committed (whole, verified) batch on the standby.
pub fn batch_name(epoch: u64) -> String {
    format!("batch-{epoch}")
}

pub fn epoch_of_batch_name(name: &str) -> Option<u64> {
    name.strip_prefix("batch-")?.parse().ok()
}

/// The pages of a batch as a short list for logs: `n` first offsets.
pub fn describe(pages: &[u64], n: usize) -> String {
    let mut s = String::new();
    for p in pages.iter().take(n) {
        let _ = write!(s, "{:#x} ", p * PAGE as u64);
    }
    if pages.len() > n {
        let _ = write!(s, "...");
    }
    s.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ram(pages: usize) -> Vec<u8> {
        vec![0u8; pages * PAGE]
    }

    fn write(ram: &mut [u8], page: usize, value: u8) {
        ram[page * PAGE..(page + 1) * PAGE].fill(value);
    }

    /// PRD core principle: P=A, Q=X, P=B between two cuts gives one batch
    /// holding P and Q once, with their final values.
    #[test]
    fn writes_between_cuts_squash_to_final_values() {
        let (p, q) = (3, 7);
        let mut live = ram(16);
        let mut shadow = ram(16);
        let mut standby = ram(16);
        write(&mut live, p, b'A');
        write(&mut live, q, b'X');
        write(&mut live, p, b'B');
        let changed = sync_changed(&live, &mut shadow, 4);
        assert_eq!(changed, [p as u64, q as u64]);
        assert_eq!(shadow, live);
        let (h, payload) = encode(2, 1, &changed, &shadow, b"dev");
        assert_eq!(payload.len(), 2 * (8 + PAGE) + 3);
        let b = decode(&h, &payload).unwrap();
        let values: Vec<(u64, u8)> = b.writes().map(|(o, d)| (o, d[0])).collect();
        assert_eq!(
            values,
            [((p * PAGE) as u64, b'B'), ((q * PAGE) as u64, b'X')]
        );
        b.apply(&mut standby).unwrap();
        assert_eq!(standby, live);
        assert_eq!(b.blob, b"dev");
        // Nothing changed since: an empty batch.
        assert!(sync_changed(&live, &mut shadow, 4).is_empty());
    }

    /// The cross-check's shadow moves only by a sealed batch: a page the
    /// batch lacks stays different from live, so it is reported again at
    /// the next cut instead of being forgotten with a failed one.
    #[test]
    fn changed_leaves_the_shadow_and_a_missed_page_stays_missed() {
        let mut live = ram(16);
        let mut shadow = ram(16);
        write(&mut live, 2, 7);
        write(&mut live, 9, 8);
        for t in [1, 3, 16, 32] {
            assert_eq!(changed(&live, &shadow, t), [2, 9], "{t}");
        }
        assert_eq!(shadow, ram(16));
        // The batch ships page 2 only (page 9's dirty bit was lost).
        let (h, payload) = encode(1, 0, &[2], &live, b"");
        decode(&h, &payload).unwrap().apply(&mut shadow).unwrap();
        let again = changed(&live, &shadow, 4);
        assert_eq!(again, [9]);
        assert_eq!(missed(&again, &[]), [9]);
    }

    #[test]
    fn any_thread_count_finds_the_same_pages() {
        let mut live = ram(37);
        for p in [0, 1, 18, 36] {
            write(&mut live, p, 1);
        }
        for t in [1, 2, 5, 37, 64] {
            let mut shadow = ram(37);
            assert_eq!(sync_changed(&live, &mut shadow, t), [0, 1, 18, 36], "{t}");
        }
    }

    #[test]
    fn a_single_flipped_byte_is_a_changed_page() {
        let mut live = ram(4);
        live[2 * PAGE + 4095] = 1;
        assert_eq!(sync_changed(&live, &mut ram(4), 3), [2]);
    }

    #[test]
    fn header_round_trips_and_rejects_garbage() {
        let h = Header {
            epoch: 5,
            parent: 4,
            pages: 2,
            blocks: 7,
            blob: 9,
            crc: 0xdead_beef,
            dev: Dev::Xor,
            dev_crc: 0x0102_0304,
            frames: 11,
            enc: Encoding::Raw,
            enc_bytes: 0,
            raw_crc: 0,
        };
        assert_eq!(Header::parse(&h.line()), Ok(h.clone()));
        assert_eq!(h.payload_len(), Ok(2 * (8 + PAGE) + 7 + 11 + 9));
        // Raw writes today's ten fields (the regression anchor, PoC-H); an
        // encoding adds two.
        assert_eq!(h.line(), "batch 5 4 2 7 9 deadbeef xor 01020304 11\n");
        let e = Header {
            enc: Encoding::Xlz4,
            enc_bytes: 100,
            raw_crc: 0xcafe_f00d,
            ..h.clone()
        };
        assert_eq!(Header::parse(&e.line()), Ok(e.clone()));
        assert!(
            e.line().ends_with(" 11 xlz4 100 cafef00d\n"),
            "{}",
            e.line()
        );
        let el = e.line();
        assert!(Header::parse(el.trim_end().trim_end_matches("cafef00d").trim_end()).is_err());
        assert_eq!(e.payload_len(), Ok(2 * 8 + 100 + 7 + 11 + 9));
        let line = h.line();
        let t = line.trim_end();
        assert!(Header::parse(&format!("{t} raw 0\n")).is_err());
        assert!(Header::parse(&format!("{t} zstd 5\n")).is_err());
        assert!(Header::parse(&format!("{t} xlz4\n")).is_err());
        assert!(Header::parse("batch 5 4 2 0 9 deadbeef raw 01020304\n").is_err());
        assert!(Header::parse("batch 5 4 2 9\n").is_err());
        assert!(Header::parse("batch 5 4 2 0 9 deadbeef\n").is_err());
        assert!(Header::parse("batch 5 4 2 0 9 deadbeef zip 01020304\n").is_err());
        assert!(Header::parse("ckpt 5 22\n").is_err());
        assert!(Header::parse("batch 5 4 2 0 9 zz raw 0 0\n").is_err());
    }

    #[test]
    fn decode_catches_corruption_and_length() {
        let mut live = ram(4);
        write(&mut live, 1, 9);
        let mut shadow = ram(4);
        let changed = sync_changed(&live, &mut shadow, 1);
        let (h, mut payload) = encode(1, 0, &changed, &shadow, b"blob");
        for at in [20, payload.len() - 1] {
            payload[at] ^= 1;
            let e = decode(&h, &payload).unwrap_err();
            assert!(e.contains("crc32c"), "{e}");
            payload[at] ^= 1;
        }
        let e = decode(&h, &payload[1..]).unwrap_err();
        assert!(e.contains("header says"), "{e}");
        // The kept prefix state continues to the payload's CRC.
        let (_, mut prefix) = decode_keeping_prefix(&h, &payload).unwrap();
        prefix.update(b"blob");
        assert_eq!(prefix.finish(), h.crc);
    }

    #[test]
    fn pages_out_of_order_or_repeated_are_refused() {
        let ram = ram(4);
        for pages in [[2u64, 1], [1, 1]] {
            let (h, payload) = encode(1, 0, &pages, &ram, b"");
            let e = decode(&h, &payload).unwrap_err();
            assert!(e.contains("not strictly ascending"), "{e}");
        }
    }

    #[test]
    fn a_page_past_the_end_is_refused() {
        let mut big = ram(8);
        write(&mut big, 7, 1);
        let changed = sync_changed(&big.clone(), &mut ram(8), 1);
        let (h, payload) = encode(1, 0, &changed, &big, b"");
        let e = decode(&h, &payload)
            .unwrap()
            .apply(&mut ram(4))
            .unwrap_err();
        assert!(e.contains("past the end"), "{e}");
    }

    /// PoC-C: a payload laid out as `encode` lays it out seals to the same
    /// header; a short one is refused.
    #[test]
    fn seal_matches_encode_and_checks_length() {
        let mut live = ram(8);
        write(&mut live, 2, 7);
        write(&mut live, 6, 9);
        let changed = sync_changed(&live, &mut ram(8), 2);
        let (h, payload) = encode(3, 2, &changed, &live, b"devs");
        let unsealed = Header {
            crc: 0,
            ..h.clone()
        };
        assert_eq!(seal(unsealed.clone(), &payload), Ok(h));
        let e = seal(
            Header {
                blob: 5,
                ..unsealed.clone()
            },
            &payload,
        )
        .unwrap_err();
        assert!(e.contains("make"), "{e}");
        // A seed with a blocks section between the pages and the device state.
        let mut seed = payload[..2 * (8 + PAGE)].to_vec();
        seed.extend_from_slice(b"ROMS");
        seed.extend_from_slice(b"devs");
        let h = seal(
            Header {
                blocks: 4,
                ..unsealed
            },
            &seed,
        )
        .unwrap();
        let b = decode(&h, &seed).unwrap();
        assert_eq!((b.blocks, b.blob), (&b"ROMS"[..], &b"devs"[..]));
        // PoC-J: held frames between the blocks and the device state.
        let mut held = seed[..2 * (8 + PAGE) + 4].to_vec();
        held.extend_from_slice(&[2, 0, 0, 0, 0xaa, 0xbb, 0, 0, 0, 0]);
        held.extend_from_slice(b"devs");
        let h = seal(Header { frames: 10, ..h }, &held).unwrap();
        let b = decode(&h, &held).unwrap();
        assert_eq!((b.blocks, b.blob), (&b"ROMS"[..], &b"devs"[..]));
        assert_eq!(frames(b.frames).unwrap(), [&[0xaa, 0xbb][..], &[][..]]);
        assert!(
            frames(&[3, 0, 0, 0, 1])
                .unwrap_err()
                .contains("3 bytes, 1 left")
        );
        assert!(frames(&[1, 0]).unwrap_err().contains("stray"));
    }

    /// PoC-H: every encoding rebuilds the raw batch on the receiver, byte
    /// for byte; raw is today's batch unchanged; the base is the
    /// receiver's RAM (the parent generation).
    #[test]
    fn encoded_pages_decode_to_the_raw_batch() {
        let mut parent = ram(8);
        write(&mut parent, 2, 7);
        write(&mut parent, 5, 3);
        let mut live = parent.clone();
        live[2 * PAGE + 10] = 1;
        write(&mut live, 4, 0);
        live[5 * PAGE..6 * PAGE].fill(0);
        let mut shadow = parent.clone();
        let changed = sync_changed(&live, &mut shadow, 2);
        assert_eq!(changed, [2, 5]);
        let (raw_h, raw) = encode(3, 2, &changed, &live, b"dev");
        let base = |p: u64| &parent[p as usize * PAGE..(p as usize + 1) * PAGE];
        for enc in [Encoding::Raw, Encoding::Zlz4, Encoding::Xlz4] {
            let (h, payload, st) = encode_pages(&raw_h, &raw, enc, base, true).unwrap();
            assert_eq!(st.changed_bytes, 1 + PAGE as u64, "{enc}");
            if enc == Encoding::Raw {
                assert_eq!((&h, &payload), (&raw_h, &raw));
                continue;
            }
            assert!(payload.len() < raw.len() / 10, "{enc}: {}", payload.len());
            decode(&h, &payload).unwrap();
            let (rh, rp) = decode_pages(&h, &payload, |p, buf| {
                buf.copy_from_slice(base(p));
                Ok(())
            })
            .unwrap();
            assert_eq!((rh, rp), (raw_h.clone(), raw.clone()), "{enc}");
        }
    }

    /// TASK-0098: an xlz4 page encoded against a base other than the one
    /// the receiver holds is refused, naming the batch, whatever its batch
    /// CRC (which covers only the encoded bytes) says.
    #[test]
    fn a_wrong_xor_base_is_refused_after_decode() {
        let mut parent = ram(4);
        write(&mut parent, 1, 7);
        let mut older = parent.clone();
        write(&mut older, 1, 5);
        let mut live = parent.clone();
        live[PAGE + 3] = 0xee;
        let (raw_h, raw) = encode(9, 8, &[1], &live, b"dev");
        let page = |r: &[u8], p: u64| r[p as usize * PAGE..(p as usize + 1) * PAGE].to_vec();
        // The sender's base is older than the receiver's parent.
        let (h, payload, _) = encode_pages(
            &raw_h,
            &raw,
            Encoding::Xlz4,
            |_| &older[PAGE..2 * PAGE],
            false,
        )
        .unwrap();
        decode(&h, &payload).unwrap();
        let e = decode_pages(&h, &payload, |p, buf| {
            buf.copy_from_slice(&page(&parent, p));
            Ok(())
        })
        .unwrap_err();
        assert!(
            e.starts_with("batch 9: pages decoded (xlz4) against parent 8: crc32c"),
            "{e}"
        );
        // The same batch decodes against the base it was encoded with.
        decode_pages(&h, &payload, |p, buf| {
            buf.copy_from_slice(&page(&older, p));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn encoded_writes_are_refused() {
        let live = ram(2);
        let (h, raw) = encode(1, 0, &[1], &live, b"");
        let (h, p, _) = encode_pages(&h, &raw, Encoding::Zlz4, |_| &[], false).unwrap();
        let b = layout(&h, &p).unwrap();
        let r = std::panic::catch_unwind(|| b.writes().count());
        assert!(r.is_err());
        assert!(
            encode_pages(&h, &p, Encoding::Zlz4, |_| &[], false)
                .unwrap_err()
                .contains("twice")
        );
    }

    #[test]
    fn missed_is_changed_minus_shipped() {
        assert_eq!(missed(&[1, 4, 9], &[0, 1, 2, 4, 9, 12]), Vec::<u64>::new());
        assert_eq!(missed(&[1, 4, 9], &[1, 9]), [4]);
        assert_eq!(missed(&[1, 4, 9], &[]), [1, 4, 9]);
        assert_eq!(missed(&[], &[3]), Vec::<u64>::new());
        assert_eq!(missed(&[5], &[1, 2, 3]), [5]);
    }

    #[test]
    fn highest_changed_leaves_both_alone() {
        let mut live = ram(6);
        write(&mut live, 1, 1);
        write(&mut live, 4, 1);
        let shadow = ram(6);
        assert_eq!(highest_changed(&live, &shadow), Some(4));
        assert_eq!(highest_changed(&shadow, &shadow), None);
        assert_eq!(shadow, ram(6));
    }

    #[test]
    fn preship_round_trips_and_merges_under_the_batch() {
        let mut ram = ram(8);
        write(&mut ram, 1, 0x11);
        write(&mut ram, 3, 0x33);
        let (ph, pp) = encode_preship(5, &[1, 3], &ram);
        let line = ph.line();
        assert_eq!(Preship::parse(&line), Some(Ok(ph)));
        assert_eq!(Preship::parse("batch 1 0 0 0 0 0 raw 0 0\n"), None);
        assert!(Preship::parse("preship 1 x 0\n").unwrap().is_err());
        let (sh, sp) = encode_loose(Loose::Seed, 2, &[1, 3], &ram);
        assert_eq!(sh.line(), format!("seed 2 2 {:08x}\n", sh.crc));
        assert_eq!(Preship::parse(&sh.line()), Some(Ok(sh)));
        assert_eq!(sp, pp);
        assert_eq!(Preship::parse("seeds 1 0 0\n"), None);
        let got = decode_preship(&ph, &pp).unwrap();
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), vec![1, 3]);
        let mut bad = pp.clone();
        bad[20] ^= 1;
        assert!(decode_preship(&ph, &bad).unwrap_err().contains("crc32c"));
        let staged: std::collections::BTreeMap<u64, Vec<u8>> =
            got.into_iter().map(|(p, d)| (p, d.to_vec())).collect();

        // Page 3 is rewritten after it was pre-shipped: the batch carries
        // its newer version, which must win; page 1 comes only from staging.
        write(&mut ram, 3, 0x34);
        write(&mut ram, 6, 0x66);
        let (h, payload) = encode(5, 4, &[3, 6], &ram, b"dev");
        let (mh, mp) = merge_staged(&h, &payload, &staged).unwrap();
        let b = decode(&mh, &mp).unwrap();
        assert_eq!(b.pages, vec![1, 3, 6]);
        assert_eq!(b.blob, b"dev");
        let mut standby = vec![0u8; ram.len()];
        b.apply(&mut standby).unwrap();
        assert_eq!(
            standby, ram,
            "staged pages under the batch give the state at the cut"
        );
        // Nothing staged: the same batch.
        let (eh, ep) = merge_staged(&h, &payload, &Default::default()).unwrap();
        assert_eq!((eh, ep), (h, payload));
    }

    #[test]
    fn acks_and_names() {
        assert_eq!(check_ack(&ack(3), 3), Ok(()));
        assert!(check_ack(&ack(2), 3).is_err());
        assert_eq!(epoch_of_batch_name(&batch_name(12)), Some(12));
        assert_eq!(epoch_of_batch_name("batch-12.staging"), None);
        assert_eq!(describe(&[1, 2, 3], 2), "0x1000 0x2000 ...");
    }
}

/// Timing of [`sync_changed`] on a real RAM image: `BENNU_BENCH_RAM=<file>
/// cargo test --release -p bennu-rig compare_speed -- --ignored --nocapture`.
#[cfg(test)]
mod bench {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "measurement, needs BENNU_BENCH_RAM"]
    fn compare_speed() {
        let path = std::env::var("BENNU_BENCH_RAM").expect("BENNU_BENCH_RAM");
        let f = std::fs::File::open(path).unwrap();
        let live = crate::mapping::Mapped::read_only(&f).unwrap();
        let live = live.as_slice();
        for threads in [1, 2, 4, 8, 16] {
            let mut times = Vec::new();
            for round in 0..5 {
                let mut shadow = live.to_vec();
                // About a hundred changed pages, as a cut at 20 txns has.
                for p in (0..shadow.len() / PAGE).step_by(300).take(100) {
                    shadow[p * PAGE + round] ^= 1;
                }
                let t = Instant::now();
                let n = sync_changed(live, &mut shadow, threads).len();
                times.push(t.elapsed().as_secs_f64() * 1e3);
                assert_eq!(n, 100);
            }
            times.sort_by(f64::total_cmp);
            println!(
                "threads {threads}: compare {} MiB: min {:.1} p50 {:.1} max {:.1} ms",
                live.len() >> 20,
                times[0],
                times[2],
                times[4]
            );
        }
    }
}
