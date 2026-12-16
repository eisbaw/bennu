//! PoC-H: encodings of a checkpoint batch's page data. Pure, no IO.
//!
//! A batch carries `n` dirty pages of [`PAGE`] bytes each. `raw` ships
//! them as they are (the batch layout of `delta.rs`). The other encodings
//! replace that section with one record per page, in the batch's page
//! order:
//!
//! ```text
//! u8 tag 0 (same): zlz4: the page is all zero; xlz4: the page equals its base
//! u8 tag 1 (lz4):  u16 LE length, an lz4 block that decompresses to PAGE bytes:
//!                  zlz4: the page; xlz4: the page XOR its base
//! u8 tag 2 (page): PAGE bytes, the page itself (when lz4 does not shrink it)
//! ```
//!
//! The base of a page under `xlz4` is the version the receiver holds: on
//! the standby its RAM file at the batch's parent generation, on the
//! primary the shadow that models it. A wrong base decodes to a wrong
//! page that nothing here catches, and under `xlz4` the error is sticky:
//! later deltas are applied on top of it. The batch header carries the
//! CRC-32C of the raw batch for that (`bennu-rig` `delta.rs`), checked
//! after decoding and before the ack (TASK-0098).

use std::fmt;

/// Guest page size, the unit of encoding.
pub const PAGE: usize = 4096;

const TAG_SAME: u8 = 0;
const TAG_LZ4: u8 = 1;
const TAG_PAGE: u8 = 2;

/// How a batch carries its page data (`--pages` in the supervisor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    /// The pages as they are; today's bytes.
    #[default]
    Raw,
    /// Zero-page markers, else lz4 of the page.
    Zlz4,
    /// XOR against the base (the last shipped version), then as zlz4.
    Xlz4,
}

impl Encoding {
    pub fn word(self) -> &'static str {
        match self {
            Encoding::Raw => "raw",
            Encoding::Zlz4 => "zlz4",
            Encoding::Xlz4 => "xlz4",
        }
    }

    pub fn parse(s: &str) -> Result<Encoding, String> {
        match s {
            "raw" => Ok(Encoding::Raw),
            "zlz4" => Ok(Encoding::Zlz4),
            "xlz4" => Ok(Encoding::Xlz4),
            _ => Err(format!("page encoding '{s}': want raw, zlz4 or xlz4")),
        }
    }

    /// Whether decoding needs each page's base.
    pub fn needs_base(self) -> bool {
        self == Encoding::Xlz4
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// What one [`encode`] call did, for the measurement (TASK-0077 step 1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Pages per tag.
    pub same: u64,
    pub lz4: u64,
    pub page: u64,
    /// Bytes that differ between each page and its base, summed (only
    /// with bases; else 0).
    pub changed_bytes: u64,
}

/// Encode `pages` (`n * PAGE` bytes) as `enc`, appending to `out`.
/// `base(i)` is the base of page `i`; it is called only for `xlz4` and
/// for the changed-bytes count when `count_changed` is set. `raw` copies
/// the pages.
pub fn encode<'b>(
    enc: Encoding,
    pages: &[u8],
    mut base: impl FnMut(usize) -> &'b [u8],
    count_changed: bool,
    out: &mut Vec<u8>,
) -> Stats {
    // The work is in a function that is not generic, so it is compiled
    // here, optimised (the workspace's dev profile), and not monomorphised
    // into an unoptimised caller: that cost about 20x per page.
    encode_dyn(enc, pages, &mut base, count_changed, out)
}

fn encode_dyn<'b>(
    enc: Encoding,
    pages: &[u8],
    base: &mut dyn FnMut(usize) -> &'b [u8],
    count_changed: bool,
    out: &mut Vec<u8>,
) -> Stats {
    assert!(pages.len().is_multiple_of(PAGE), "page data is whole pages");
    let mut st = Stats::default();
    let mut x = [0u8; PAGE];
    let mut z = vec![0u8; lz4_flex::block::get_maximum_output_size(PAGE)];
    for (i, page) in pages.as_chunks::<PAGE>().0.iter().enumerate() {
        let b = (enc.needs_base() || count_changed).then(|| base(i));
        if let Some(b) = b.filter(|_| count_changed) {
            st.changed_bytes += changed_bytes(page, b) as u64;
        }
        let src: &[u8] = match enc {
            Encoding::Raw => {
                out.extend_from_slice(page);
                continue;
            }
            Encoding::Zlz4 => page,
            Encoding::Xlz4 => {
                let b = b.expect("xlz4 has a base");
                for ((o, p), q) in x.iter_mut().zip(page).zip(b) {
                    *o = p ^ q;
                }
                &x
            }
        };
        if src.iter().all(|&v| v == 0) {
            out.push(TAG_SAME);
            st.same += 1;
            continue;
        }
        let n = lz4_flex::block::compress_into(src, &mut z)
            .expect("bound from get_maximum_output_size");
        // Tag and a 2-byte length: worth it only below a whole page.
        if n + 2 < PAGE {
            out.push(TAG_LZ4);
            out.extend_from_slice(&(n as u16).to_le_bytes());
            out.extend_from_slice(&z[..n]);
            st.lz4 += 1;
        } else {
            out.push(TAG_PAGE);
            out.extend_from_slice(page);
            st.page += 1;
        }
    }
    st
}

/// Decode `n` pages of `enc` from `section`, appending `n * PAGE` bytes to
/// `out`. `base(i, buf)` fills `buf` with the base of page `i` (`xlz4`
/// only). The section must be consumed exactly.
pub fn decode(
    enc: Encoding,
    section: &[u8],
    n: usize,
    mut base: impl FnMut(usize, &mut [u8; PAGE]) -> Result<(), String>,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    // Not generic, as in [`encode`].
    decode_dyn(enc, section, n, &mut base, out)
}

/// `decode`'s base: fills its buffer with page `i`'s base.
type FillBase<'a> = dyn FnMut(usize, &mut [u8; PAGE]) -> Result<(), String> + 'a;

fn decode_dyn(
    enc: Encoding,
    section: &[u8],
    n: usize,
    base: &mut FillBase,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    if enc == Encoding::Raw {
        if section.len() != n * PAGE {
            return Err(format!("raw pages: {} bytes for {n} pages", section.len()));
        }
        out.extend_from_slice(section);
        return Ok(());
    }
    let mut rest = section;
    let mut page = [0u8; PAGE];
    let mut b = [0u8; PAGE];
    for i in 0..n {
        let (&tag, tail) = rest
            .split_first()
            .ok_or_else(|| format!("{enc} pages: section ends at page {i} of {n}"))?;
        rest = tail;
        match tag {
            TAG_SAME => page.fill(0),
            TAG_LZ4 => {
                let (len, tail) = rest
                    .split_first_chunk::<2>()
                    .ok_or_else(|| format!("{enc} pages: page {i}: no lz4 length"))?;
                let len = u16::from_le_bytes(*len) as usize;
                if tail.len() < len {
                    return Err(format!(
                        "{enc} pages: page {i}: lz4 block of {len} bytes, {} left",
                        tail.len()
                    ));
                }
                let (block, tail) = tail.split_at(len);
                rest = tail;
                let got = lz4_flex::block::decompress_into(block, &mut page)
                    .map_err(|e| format!("{enc} pages: page {i}: lz4: {e}"))?;
                if got != PAGE {
                    return Err(format!(
                        "{enc} pages: page {i}: lz4 gave {got} bytes, want {PAGE}"
                    ));
                }
            }
            TAG_PAGE => {
                let (p, tail) = rest
                    .split_first_chunk::<PAGE>()
                    .ok_or_else(|| format!("{enc} pages: page {i}: short whole page"))?;
                rest = tail;
                out.extend_from_slice(p);
                continue;
            }
            t => return Err(format!("{enc} pages: page {i}: unknown tag {t}")),
        }
        if enc == Encoding::Xlz4 {
            base(i, &mut b)?;
            for (o, q) in page.iter_mut().zip(&b) {
                *o ^= q;
            }
        }
        out.extend_from_slice(&page);
    }
    if !rest.is_empty() {
        return Err(format!(
            "{enc} pages: {} stray byte(s) after {n} pages",
            rest.len()
        ));
    }
    Ok(())
}

/// Bytes at which `a` and `b` differ (equal lengths).
pub fn changed_bytes(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len(), "changed_bytes: lengths");
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator, so the tests need no crate.
    fn noise(seed: u64, len: usize) -> Vec<u8> {
        let mut s = seed | 1;
        (0..len)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                s as u8
            })
            .collect()
    }

    /// Pages of every kind: zero, sparse, text-like, incompressible, and
    /// a page equal to its base.
    fn fixture() -> (Vec<u8>, Vec<u8>) {
        let mut base = noise(1, 5 * PAGE);
        base[..PAGE].fill(0);
        let mut pages = base.clone();
        // Page 0 stays zero (zlz4: same) and equal to its base (xlz4: same).
        // Page 1: a few bytes change.
        pages[PAGE + 7] ^= 0x40;
        pages[PAGE + 900] = 3;
        // Page 2: compressible content, unlike its base.
        pages[2 * PAGE..3 * PAGE].copy_from_slice(&b"key=value;".repeat(PAGE / 10 + 1)[..PAGE]);
        // Page 3: incompressible and all new.
        pages[3 * PAGE..4 * PAGE].copy_from_slice(&noise(99, PAGE));
        // Page 4: unchanged noise.
        (pages, base)
    }

    fn round_trip(enc: Encoding) -> (Stats, usize) {
        let (pages, base) = fixture();
        let mut out = Vec::new();
        let st = encode(
            enc,
            &pages,
            |i| &base[i * PAGE..(i + 1) * PAGE],
            true,
            &mut out,
        );
        let mut back = Vec::new();
        decode(
            enc,
            &out,
            5,
            |i, b| {
                b.copy_from_slice(&base[i * PAGE..(i + 1) * PAGE]);
                Ok(())
            },
            &mut back,
        )
        .unwrap();
        assert_eq!(back, pages, "{enc}");
        (st, out.len())
    }

    #[test]
    fn every_encoding_round_trips() {
        let (raw, raw_len) = round_trip(Encoding::Raw);
        assert_eq!(raw_len, 5 * PAGE);
        assert_eq!((raw.same, raw.lz4, raw.page), (0, 0, 0));
        let (z, z_len) = round_trip(Encoding::Zlz4);
        assert_eq!((z.same, z.page), (1, 3), "{z:?}");
        assert!(z_len < raw_len);
        let (x, x_len) = round_trip(Encoding::Xlz4);
        // Pages 0 and 4 equal their base; 1 is a sparse delta; 2 and 3 are
        // rewritten whole, so their XOR is noise: shipped as pages (zlz4
        // compresses page 2 better, the price of a whole rewrite under XOR).
        assert_eq!((x.same, x.lz4, x.page), (2, 1, 2), "{x:?}");
        assert!(x_len < z_len, "{x_len} {z_len}");
        assert_eq!(x.changed_bytes, z.changed_bytes);
    }

    #[test]
    fn a_sparse_change_is_small_under_xor() {
        let base = noise(5, PAGE);
        let mut page = base.clone();
        page[100] ^= 1;
        let mut out = Vec::new();
        let st = encode(Encoding::Xlz4, &page, |_| &base, true, &mut out);
        assert_eq!(st.changed_bytes, 1);
        assert!(out.len() < 40, "{}", out.len());
    }

    /// The planted bug's mechanism: a delta against another version of the
    /// page decodes, without error, to a page that is not the one sent.
    #[test]
    fn a_wrong_base_decodes_to_a_wrong_page_silently() {
        let older = noise(7, PAGE);
        let mut held = older.clone();
        held[10] ^= 0xff;
        let mut page = held.clone();
        page[20] ^= 0x0f;
        let mut out = Vec::new();
        encode(Encoding::Xlz4, &page, |_| &older, false, &mut out);
        let mut back = Vec::new();
        decode(
            Encoding::Xlz4,
            &out,
            1,
            |_, b| {
                b.copy_from_slice(&held);
                Ok(())
            },
            &mut back,
        )
        .unwrap();
        assert_ne!(back, page);
        assert_eq!(changed_bytes(&back, &page), 1);
    }

    #[test]
    fn a_damaged_section_is_refused_with_its_page() {
        let (pages, base) = fixture();
        let mut out = Vec::new();
        encode(
            Encoding::Zlz4,
            &pages,
            |i| &base[i * PAGE..],
            false,
            &mut out,
        );
        let none = |_: usize, _: &mut [u8; PAGE]| Ok(());
        let e = decode(
            Encoding::Zlz4,
            &out[..out.len() - 1],
            5,
            none,
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(e.contains("page 4"), "{e}");
        let mut extra = out.clone();
        extra.push(0);
        let e = decode(Encoding::Zlz4, &extra, 5, none, &mut Vec::new()).unwrap_err();
        assert!(e.contains("stray"), "{e}");
        let mut bad = out.clone();
        bad[0] = 9;
        let e = decode(Encoding::Zlz4, &bad, 5, none, &mut Vec::new()).unwrap_err();
        assert!(e.contains("unknown tag 9"), "{e}");
        let e = decode(Encoding::Raw, &pages[1..], 5, none, &mut Vec::new()).unwrap_err();
        assert!(e.contains("raw pages"), "{e}");
    }

    #[test]
    fn words_round_trip() {
        for e in [Encoding::Raw, Encoding::Zlz4, Encoding::Xlz4] {
            assert_eq!(Encoding::parse(e.word()), Ok(e));
        }
        assert!(Encoding::parse("zstd").is_err());
    }
}

/// Timing: `cargo test -p bennu-pagecodec encode_speed -- --ignored --nocapture`.
#[cfg(test)]
mod bench {
    use super::*;
    use std::time::Instant;

    #[test]
    #[ignore = "measurement"]
    fn encode_speed() {
        let n = 500;
        let mut base = vec![0u8; n * PAGE];
        for (i, b) in base.iter_mut().enumerate() {
            *b = (i * 31 % 251) as u8;
        }
        let mut pages = base.clone();
        for p in 0..n {
            for k in 0..136 {
                pages[p * PAGE + k * 29] ^= 0x55;
            }
        }
        for enc in [Encoding::Zlz4, Encoding::Xlz4] {
            let mut out = Vec::new();
            let t = Instant::now();
            let st = encode(
                enc,
                &pages,
                |i| &base[i * PAGE..(i + 1) * PAGE],
                true,
                &mut out,
            );
            let e = t.elapsed();
            let mut back = Vec::new();
            let t = Instant::now();
            decode(
                enc,
                &out,
                n,
                |i, b| {
                    b.copy_from_slice(&base[i * PAGE..(i + 1) * PAGE]);
                    Ok(())
                },
                &mut back,
            )
            .unwrap();
            println!(
                "{enc}: {n} pages -> {} bytes, encode {:?}, decode {:?}, {st:?}",
                out.len(),
                e,
                t.elapsed()
            );
        }
    }
}
