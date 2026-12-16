//! Full-state comparison oracle, RAM-only PoCs (TESTING.md "Full-state
//! oracle", PRD invariant 5), the part PoC-A2 needs:
//!
//! - RAM: two RAM images (host-side reads of `memory-backend-file`s, a path
//!   independent of QEMU's RAM-save code) compared page by page; every
//!   differing page reported with its guest physical address.
//! - Device state: two device-state migration streams parsed by QEMU's
//!   `scripts/analyze-migration.py -d state` (PRD decision 7), the JSON
//!   flattened to `section/field[index]` paths, every differing field
//!   reported by name.
//!
//! - Non-shared RAM blocks (BIOS, option ROMs, ACPI blobs): the list in
//!   `acceptance/ramblocks.expected` against `info ramblock`, and each
//!   block read per its listed path (`pmemsave` where the guest maps it,
//!   else QEMU's memory at the block's HVA), never through migration.
//!
//! - Device state at promotion: the primary's state at a cut against the
//!   standby's after loading it ([`dev_compare`]), modulo the single-field
//!   entries of `acceptance/devstate.ignore`, skipping only the stock
//!   save's RAM section; it reports the sections and fields it compared
//!   and requires cpu and kvmclock among them.
//!
//! Known gaps: `acceptance/BLINDSPOTS.md`. A device-only load writes one
//! guest page (kvmclock, 0x198a000 on the reference guest), so compare a
//! standby's RAM before it loads.

use std::path::Path;
use std::process::Command;

use crate::delta::PAGE;

/// q35 puts guest RAM below 4 GiB up to this size (`pc_q35.c`: lowmem is
/// 0xb0000000 for guests smaller than that, else [`Q35_SPLIT_LOWMEM`]);
/// the rest goes at 4 GiB and up. Default `max-ram-below-4g` assumed (the
/// rig never sets it).
const Q35_LOWMEM: u64 = 0xb000_0000;
const Q35_SPLIT_LOWMEM: u64 = 0x8000_0000;
const FOUR_GIB: u64 = 1 << 32;

/// Guest physical address of byte `offset` of the main RAM block of a q35
/// guest with `ram_size` bytes. The RAM file starts at guest address 0;
/// a guest of [`Q35_LOWMEM`] or more has its first 2 GiB there and the
/// rest from 4 GiB.
pub fn gpa(offset: u64, ram_size: u64) -> Result<u64, String> {
    if offset >= ram_size {
        return Err(format!("offset {offset:#x} is past RAM ({ram_size:#x})"));
    }
    if ram_size >= Q35_LOWMEM && offset >= Q35_SPLIT_LOWMEM {
        return Ok(FOUR_GIB + (offset - Q35_SPLIT_LOWMEM));
    }
    Ok(offset)
}

/// The RAM-file offset of guest address `gpa` ([`gpa`]'s inverse), for a
/// page index as QEMU counts them. Pure.
pub fn offset(gpa: u64, ram_size: u64) -> u64 {
    if ram_size >= Q35_LOWMEM && gpa >= FOUR_GIB {
        gpa - FOUR_GIB + Q35_SPLIT_LOWMEM
    } else {
        gpa
    }
}

/// [`ram_diff`] of two RAM files of equal length, read in chunks with
/// `read`: a hole in a tmpfs file reads as zeros without allocating, and
/// neither file is held whole in memory (the scale sweep's 8 GiB guests).
pub fn ram_diff_files(a: &Path, b: &Path) -> Result<Vec<PageDiff>, String> {
    use std::io::Read;
    const CHUNK: usize = 64 << 20;
    let open = |p: &Path| {
        let f = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let len = f
            .metadata()
            .map_err(|e| format!("{}: {e}", p.display()))?
            .len();
        Ok::<_, String>((f, len))
    };
    let ((mut fa, size), (mut fb, size_b)) = (open(a)?, open(b)?);
    if size != size_b {
        return Err(format!("RAM sizes differ: {size} and {size_b}"));
    }
    let (mut ba, mut bb) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
    let mut out = Vec::new();
    let mut off = 0u64;
    while off < size {
        let n = usize::try_from((size - off).min(CHUNK as u64)).map_err(|e| e.to_string())?;
        fa.read_exact(&mut ba[..n])
            .map_err(|e| format!("{}: {e}", a.display()))?;
        fb.read_exact(&mut bb[..n])
            .map_err(|e| format!("{}: {e}", b.display()))?;
        for (i, (pa, pb)) in ba[..n].chunks(PAGE).zip(bb[..n].chunks(PAGE)).enumerate() {
            if pa != pb {
                let first_byte = pa.iter().zip(pb).position(|(x, y)| x != y).unwrap_or(0);
                out.push(PageDiff {
                    gpa: gpa(off + (i * PAGE) as u64, size)?,
                    first_byte,
                });
            }
        }
        off += n as u64;
    }
    Ok(out)
}

/// One differing page: its guest address and the first differing byte in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageDiff {
    pub gpa: u64,
    pub first_byte: usize,
}

/// Every page where `a` and `b` differ, ascending. Equal lengths required.
pub fn ram_diff(a: &[u8], b: &[u8]) -> Result<Vec<PageDiff>, String> {
    if a.len() != b.len() {
        return Err(format!("RAM sizes differ: {} and {}", a.len(), b.len()));
    }
    let size = a.len() as u64;
    let mut out = Vec::new();
    for (i, (pa, pb)) in a.chunks(PAGE).zip(b.chunks(PAGE)).enumerate() {
        if pa != pb {
            let first_byte = pa.iter().zip(pb).position(|(x, y)| x != y).unwrap_or(0);
            out.push(PageDiff {
                gpa: gpa((i * PAGE) as u64, size)?,
                first_byte,
            });
        }
    }
    Ok(out)
}

/// The report: `ram-equal` or one `ram-differs <gpa> byte <n>` line per
/// page, the first `limit` of them, then the count.
pub fn render_ram(d: &[PageDiff], limit: usize) -> String {
    if d.is_empty() {
        return "ram-equal\n".to_string();
    }
    let mut s: String = d
        .iter()
        .take(limit)
        .map(|p| format!("ram-differs {:#x} byte {}\n", p.gpa, p.first_byte))
        .collect();
    s.push_str(&format!("ram-differing-pages {}\n", d.len()));
    s
}

/// One differing device field (`None`: present on one side only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDiff {
    pub path: String,
    pub a: Option<String>,
    pub b: Option<String>,
}

/// Every field whose value differs between two `analyze-migration.py -d
/// state` outputs, in the order of `a` (then fields only `b` has).
pub fn dev_diff(a_json: &str, b_json: &str) -> Result<Vec<FieldDiff>, String> {
    Ok(diff_fields(&flatten(a_json)?, &flatten(b_json)?))
}

/// [`dev_diff`] of flattened fields. Pure.
fn diff_fields(a: &[(String, String)], b: &[(String, String)]) -> Vec<FieldDiff> {
    let bmap: std::collections::HashMap<&str, &str> =
        b.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let amap: std::collections::HashMap<&str, &str> =
        a.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut out = Vec::new();
    for (k, v) in a {
        match bmap.get(k.as_str()) {
            Some(w) if w == v => {}
            w => out.push(FieldDiff {
                path: k.clone(),
                a: Some(v.clone()),
                b: w.map(|s| s.to_string()),
            }),
        }
    }
    for (k, v) in b {
        if !amap.contains_key(k.as_str()) {
            out.push(FieldDiff {
                path: k.clone(),
                a: None,
                b: Some(v.clone()),
            });
        }
    }
    out
}

pub fn render_dev(d: &[FieldDiff]) -> String {
    if d.is_empty() {
        return "dev-equal\n".to_string();
    }
    let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| "absent".into());
    d.iter()
        .map(|f| format!("dev-differs {} {} {}\n", f.path, opt(&f.a), opt(&f.b)))
        .collect()
}

/// One entry of `acceptance/devstate.ignore`: a single field, by its full
/// path, and why it may differ; with `mask`, only those bits of a hex
/// value may differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreEntry {
    pub path: String,
    pub mask: Option<u64>,
    pub reason: String,
}

impl IgnoreEntry {
    /// Whether this entry covers `d`: its path, and, with a mask, two hex
    /// values that differ in masked bits only. Pure.
    pub fn covers(&self, d: &FieldDiff) -> bool {
        let hex = |v: &Option<String>| {
            v.as_deref()
                .and_then(|s| s.strip_prefix("0x"))
                .and_then(|h| u64::from_str_radix(h, 16).ok())
        };
        self.path == d.path
            && self.mask.is_none_or(|m| match (hex(&d.a), hex(&d.b)) {
                (Some(a), Some(b)) => (a ^ b) & !m == 0,
                _ => false,
            })
    }
}

/// `<section (id)>/<field>[ ^<mask>] | <reason>` lines; `#` comments.
/// Every entry names one field of one section: no wildcards, no bare
/// sections, no duplicates. Pure.
pub fn parse_ignore_list(text: &str) -> Result<Vec<IgnoreEntry>, String> {
    let mut out: Vec<IgnoreEntry> = Vec::new();
    for l in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        let (lhs, reason) = l
            .split_once(" | ")
            .map(|(p, r)| (p.trim(), r.trim()))
            .ok_or_else(|| format!("devstate.ignore: want '<field path> | <reason>', got '{l}'"))?;
        let (path, mask) = match lhs.rsplit_once(" ^0x") {
            Some((p, m)) => (
                p,
                Some(
                    u64::from_str_radix(m, 16)
                        .map_err(|e| format!("devstate.ignore: '{l}': mask: {e}"))?,
                ),
            ),
            None => (lhs, None),
        };
        let field = section_of(path).and_then(|s| path.get(s.len() + 1..));
        if reason.is_empty() || path.contains('*') || field.is_none_or(str::is_empty) {
            return Err(format!(
                "devstate.ignore: '{l}': want one field '<section (id)>/<field>' and a reason, no wildcards"
            ));
        }
        if out.iter().any(|e| e.path == path) {
            return Err(format!("devstate.ignore: '{path}' listed twice"));
        }
        out.push(IgnoreEntry {
            mask,
            path: path.to_string(),
            reason: reason.to_string(),
        });
    }
    Ok(out)
}

/// The section of a flattened path: up to the first `<name> (<id>)`
/// followed by `/` or the end (section names may contain `/`). Pure.
pub fn section_of(path: &str) -> Option<&str> {
    let mut from = 0;
    while let Some(i) = path[from..].find(" (").map(|i| i + from) {
        let rest = &path[i + 2..];
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let end = i + 2 + digits;
        if digits > 0 && path[end..].starts_with(')') {
            let after = &path[end + 1..];
            if after.is_empty() || after.starts_with('/') {
                return Some(&path[..end + 1]);
            }
        }
        from = i + 2;
    }
    None
}

/// The stock save's RAM section. A device-state compare skips it: it
/// lists RAM blocks (x-bennu-cut's device state has none), and RAM and
/// the non-shared blocks have their own oracles.
const RAM_SECTION: &str = "ram";
/// Sections a device-state compare must include, or it compared nothing
/// that matters.
pub const REQUIRED_SECTIONS: [&str; 2] = ["cpu", "kvmclock"];

/// A device-state compare: what it covered, what differs, and what
/// differs only in ignore-listed fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevCompare {
    pub sections: usize,
    pub fields: usize,
    pub diffs: Vec<FieldDiff>,
    pub ignored: Vec<FieldDiff>,
}

/// Compare two flattened device states modulo `ignore`. Fails if either
/// side lacks a [`REQUIRED_SECTIONS`] section. Pure.
pub fn dev_compare_fields(
    a: &[(String, String)],
    b: &[(String, String)],
    ignore: &[IgnoreEntry],
) -> Result<DevCompare, String> {
    let keep = |fields: &[(String, String)]| -> Vec<(String, String)> {
        fields
            .iter()
            .filter(|(p, _)| section_of(p).is_none_or(|s| section_name(s) != RAM_SECTION))
            .cloned()
            .collect()
    };
    let (a, b) = (keep(a), keep(b));
    require_sections(&a, &b)?;
    let paths: std::collections::BTreeSet<&str> =
        a.iter().chain(&b).map(|(p, _)| p.as_str()).collect();
    let sections: std::collections::BTreeSet<&str> =
        paths.iter().map(|p| section_of(p).unwrap_or(p)).collect();
    let (ignored, diffs) = split_ignored(diff_fields(&a, &b), ignore);
    Ok(DevCompare {
        sections: sections.len(),
        fields: paths.len(),
        diffs,
        ignored,
    })
}

/// `(ignored, differing)`: differences on an ignore-listed path, and the
/// rest. Pure.
fn split_ignored(d: Vec<FieldDiff>, ignore: &[IgnoreEntry]) -> (Vec<FieldDiff>, Vec<FieldDiff>) {
    d.into_iter()
        .partition(|d| ignore.iter().any(|e| e.covers(d)))
}

/// The fields of two `-d state` outputs that differ modulo `ignore`,
/// without the vacuity check: for fixtures holding a single section.
pub fn differing_modulo(
    a_json: &str,
    b_json: &str,
    ignore: &[IgnoreEntry],
) -> Result<Vec<FieldDiff>, String> {
    let d = diff_fields(&flatten(a_json)?, &flatten(b_json)?);
    Ok(split_ignored(d, ignore).1)
}

/// `serial (22)` -> `serial`. Pure.
pub fn section_name(s: &str) -> &str {
    s.rsplit_once(" (").map_or(s, |(n, _)| n)
}

fn require_sections(a: &[(String, String)], b: &[(String, String)]) -> Result<(), String> {
    for (side, f) in [("a", a), ("b", b)] {
        for want in REQUIRED_SECTIONS {
            if !f
                .iter()
                .any(|(p, _)| section_of(p).is_some_and(|s| section_name(s) == want))
            {
                return Err(format!(
                    "device-state compare vacuous: side {side} has no '{want}' section"
                ));
            }
        }
    }
    Ok(())
}

/// [`dev_compare_fields`] of two `analyze-migration.py -d state` outputs.
pub fn dev_compare(
    a_json: &str,
    b_json: &str,
    ignore: &[IgnoreEntry],
) -> Result<DevCompare, String> {
    dev_compare_fields(&flatten(a_json)?, &flatten(b_json)?, ignore)
}

/// The report: `dev-compared sections <n> fields <m>`, one
/// `dev-ignored <path> <a> <b>` per ignore-listed difference, then
/// `dev-equal` or the `dev-differs` lines. Pure.
pub fn render_compare(c: &DevCompare) -> String {
    let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| "absent".into());
    let mut s = format!(
        "dev-compared sections {} fields {} (ram section skipped; includes {})\n",
        c.sections,
        c.fields,
        REQUIRED_SECTIONS.join(", ")
    );
    for f in &c.ignored {
        s.push_str(&format!(
            "dev-ignored {} {} {}\n",
            f.path,
            opt(&f.a),
            opt(&f.b)
        ));
    }
    s.push_str(&render_dev(&c.diffs));
    s
}

/// Offset of the first field of device section `name` in a migration
/// stream: after its `QEMU_VM_SECTION_FULL` header (type, section id,
/// name length and name, instance id, version id). The section must occur
/// exactly once. Pure.
pub fn section_fields_at(stream: &[u8], name: &str) -> Result<usize, String> {
    const SECTION_FULL: u8 = 0x04;
    let n = name.len();
    let len = u8::try_from(n).map_err(|_| format!("section name '{name}' too long"))?;
    let hits: Vec<usize> = (0..stream.len().saturating_sub(6 + n + 8))
        .filter(|&i| {
            stream[i] == SECTION_FULL
                && stream[i + 5] == len
                && &stream[i + 6..i + 6 + n] == name.as_bytes()
        })
        .collect();
    match hits[..] {
        [i] => Ok(i + 6 + n + 8),
        _ => Err(format!(
            "section '{name}' found {} times in the device state, want once",
            hits.len()
        )),
    }
}

/// QEMU's parser in the submodule this binary was built from.
const ANALYZE_MIGRATION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../qemu/scripts/analyze-migration.py"
);

/// The device state of a migration stream file as `analyze-migration.py
/// -d state` prints it (JSON). Needs `python3` (the dev shell has it).
pub fn dev_state(stream: &Path) -> Result<String, String> {
    let out = Command::new("python3")
        .args(["-I", ANALYZE_MIGRATION, "-d", "state", "-f"])
        .arg(stream)
        .output()
        .map_err(|e| format!("python3 {ANALYZE_MIGRATION}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "analyze-migration.py -f {} failed ({}): {}",
            stream.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("analyze-migration.py output: {e}"))
}

/// `(path, scalar)` for every scalar of a JSON document, in document
/// order: object keys joined with `/`, array elements as `[i]`. Strings
/// are unquoted (no escapes beyond `\"` and `\\` are expected from
/// analyze-migration.py; others are kept verbatim).
pub fn flatten(json: &str) -> Result<Vec<(String, String)>, String> {
    let mut p = Parser {
        s: json.as_bytes(),
        i: 0,
    };
    let mut out = Vec::new();
    p.value(String::new(), &mut out)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("JSON: trailing data at byte {}", p.i));
    }
    Ok(out)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn err(&self, what: &str) -> String {
        format!("JSON: {what} at byte {}", self.i)
    }

    fn eat(&mut self, c: u8) -> Result<(), String> {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(self.err(&format!("expected '{}'", c as char)))
        }
    }

    fn value(&mut self, path: String, out: &mut Vec<(String, String)>) -> Result<(), String> {
        self.ws();
        match self.s.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(());
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.eat(b':')?;
                    let sub = if path.is_empty() {
                        k
                    } else {
                        format!("{path}/{k}")
                    };
                    self.value(sub, out)?;
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(());
                        }
                        _ => return Err(self.err("expected ',' or '}'")),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(());
                }
                let mut n = 0;
                loop {
                    self.value(format!("{path}[{n}]"), out)?;
                    n += 1;
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(());
                        }
                        _ => return Err(self.err("expected ',' or ']'")),
                    }
                }
            }
            Some(b'"') => {
                let v = self.string()?;
                out.push((path, v));
                Ok(())
            }
            Some(_) => {
                let start = self.i;
                while self
                    .s
                    .get(self.i)
                    .is_some_and(|c| !matches!(c, b',' | b'}' | b']') && !c.is_ascii_whitespace())
                {
                    self.i += 1;
                }
                if start == self.i {
                    return Err(self.err("expected a value"));
                }
                out.push((
                    path,
                    String::from_utf8_lossy(&self.s[start..self.i]).into_owned(),
                ));
                Ok(())
            }
            None => Err(self.err("unexpected end")),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut v = Vec::new();
        loop {
            match self.s.get(self.i) {
                Some(b'"') => {
                    self.i += 1;
                    return Ok(String::from_utf8_lossy(&v).into_owned());
                }
                Some(b'\\') if matches!(self.s.get(self.i + 1), Some(b'"' | b'\\')) => {
                    v.push(self.s[self.i + 1]);
                    self.i += 2;
                }
                Some(&c) => {
                    v.push(c);
                    self.i += 1;
                }
                None => return Err(self.err("unterminated string")),
            }
        }
    }
}

/// One row of HMP `info ramblock`. Pure data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RamBlock {
    pub name: String,
    pub used: u64,
    /// QEMU's host virtual address of the block.
    pub hva: u64,
}

/// The rows of HMP `info ramblock` (columns: name, page size as `<n> <unit>`,
/// offset, used, total, HVA, ro/rw). Pure.
pub fn parse_ramblocks(info: &str) -> Result<Vec<RamBlock>, String> {
    let hex = |s: &str| {
        u64::from_str_radix(s.trim_start_matches("0x"), 16)
            .map_err(|e| format!("info ramblock: '{s}': {e}"))
    };
    let mut out = Vec::new();
    for l in info.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if l.starts_with("Block Name") {
            continue;
        }
        match l.split_whitespace().collect::<Vec<_>>()[..] {
            [name, _, _, _offset, used, _total, hva, _ro] => out.push(RamBlock {
                name: name.to_string(),
                used: hex(used)?,
                hva: hex(hva)?,
            }),
            _ => return Err(format!("info ramblock: unexpected row '{l}'")),
        }
    }
    Ok(out)
}

/// How the oracle reads a non-shared block, outside QEMU's migration code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockPath {
    /// QMP `pmemsave` at this guest physical address (the block is mapped
    /// there).
    Pmemsave(u64),
    /// QEMU's own memory, read by the host at the block's HVA
    /// (`/proc/<pid>/mem`): for blocks the guest does not map.
    ProcMem,
}

/// One entry of `acceptance/ramblocks.expected`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockSpec {
    pub name: String,
    /// `mutable`: QEMU rebuilds it from its own state (ACPI, when the
    /// firmware reads it after a reset); `static`: files and machine only.
    pub mutable: bool,
    pub path: BlockPath,
}

/// `<name> static|mutable pmemsave <gpa>|proc-mem` lines; `#` comments. Pure.
pub fn parse_block_list(text: &str) -> Result<Vec<BlockSpec>, String> {
    let mut out = Vec::new();
    for l in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        let bad = || {
            format!("ramblocks: want '<name> static|mutable pmemsave <gpa>|proc-mem', got '{l}'")
        };
        let w: Vec<&str> = l.split_whitespace().collect();
        let mutable = match w.get(1) {
            Some(&"static") => false,
            Some(&"mutable") => true,
            _ => return Err(bad()),
        };
        let path = match w[2..] {
            ["pmemsave", gpa] => BlockPath::Pmemsave(
                u64::from_str_radix(gpa.trim_start_matches("0x"), 16).map_err(|_| bad())?,
            ),
            ["proc-mem"] => BlockPath::ProcMem,
            _ => return Err(bad()),
        };
        out.push(BlockSpec {
            name: w[0].to_string(),
            mutable,
            path,
        });
    }
    Ok(out)
}

/// The non-shared blocks of `info` (every block but `shared`) against the
/// list: an unlisted block, or a listed one QEMU does not have, is an
/// error naming it. Pure.
pub fn check_block_list(info: &[RamBlock], shared: &str, list: &[BlockSpec]) -> Result<(), String> {
    for b in info.iter().filter(|b| b.name != shared) {
        if !list.iter().any(|s| s.name == b.name) {
            return Err(format!(
                "unlisted RAM block '{}' ({:#x} bytes): acceptance/ramblocks.expected must name it",
                b.name, b.used
            ));
        }
    }
    for s in list {
        if !info.iter().any(|b| b.name == s.name) {
            return Err(format!(
                "listed RAM block '{}' is not in info ramblock",
                s.name
            ));
        }
    }
    Ok(())
}

/// The records of an `x-bennu-cut` blocks section: `(name, offset of the
/// contents in the section, length)`. Pure.
pub fn parse_blocks_section(s: &[u8]) -> Result<Vec<(String, usize, usize)>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let take = |pos: &mut usize, n: usize| -> Result<std::ops::Range<usize>, String> {
        let end = pos
            .checked_add(n)
            .filter(|&e| e <= s.len())
            .ok_or_else(|| format!("blocks section truncated at byte {pos}"))?;
        let r = *pos..end;
        *pos = end;
        Ok(r)
    };
    while pos < s.len() {
        let nlen = u32::from_le_bytes(s[take(&mut pos, 4)?].try_into().expect("4 bytes")) as usize;
        let name = String::from_utf8(s[take(&mut pos, nlen)?].to_vec())
            .map_err(|e| format!("blocks section: name: {e}"))?;
        let len = u64::from_le_bytes(s[take(&mut pos, 8)?].try_into().expect("8 bytes"));
        let len = usize::try_from(len).map_err(|e| e.to_string())?;
        let r = take(&mut pos, len)?;
        out.push((name, r.start, len));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "              Block Name    PSize              Offset               Used              Total                HVA  RO
                    ram0    4 KiB  0x0000000000000000 0x0000000008000000 0x0000000008000000 0x000074983ffff000  rw
                 pc.bios    4 KiB  0x0000000008000000 0x0000000000040000 0x0000000000040000 0x000074984c400000  ro
      /rom@etc/acpi/rsdp    4 KiB  0x00000000082c0000 0x0000000000001000 0x0000000000001000 0x000074983ee00000  ro
";

    #[test]
    fn ramblocks_parse_and_must_all_be_listed() {
        let info = parse_ramblocks(INFO).unwrap();
        assert_eq!(info.len(), 3);
        assert_eq!(
            info[1],
            RamBlock {
                name: "pc.bios".into(),
                used: 0x40000,
                hva: 0x7498_4c40_0000
            }
        );
        let list = parse_block_list(
            "# c\npc.bios static pmemsave 0xfffc0000\n/rom@etc/acpi/rsdp mutable proc-mem\n",
        )
        .unwrap();
        assert_eq!(list[0].path, BlockPath::Pmemsave(0xfffc_0000));
        assert!(list[1].mutable && list[1].path == BlockPath::ProcMem);
        assert_eq!(check_block_list(&info, "ram0", &list), Ok(()));
        let e = check_block_list(&info, "ram0", &list[..1]).unwrap_err();
        assert!(e.contains("unlisted RAM block '/rom@etc/acpi/rsdp'"), "{e}");
        let e = check_block_list(&info[..2], "ram0", &list).unwrap_err();
        assert!(e.contains("not in info ramblock"), "{e}");
        assert!(parse_block_list("pc.bios rom proc-mem").is_err());
        assert!(parse_ramblocks("pc.bios 4 KiB").is_err());
    }

    #[test]
    fn blocks_section_records() {
        let mut s = Vec::new();
        for (name, data) in [("pc.bios", &b"BIOS"[..]), ("x", &b""[..])] {
            s.extend_from_slice(&(name.len() as u32).to_le_bytes());
            s.extend_from_slice(name.as_bytes());
            s.extend_from_slice(&(data.len() as u64).to_le_bytes());
            s.extend_from_slice(data);
        }
        let r = parse_blocks_section(&s).unwrap();
        assert_eq!(
            r,
            [("pc.bios".to_string(), 19, 4), ("x".to_string(), 36, 0)]
        );
        assert_eq!(&s[19..23], b"BIOS");
        assert!(parse_blocks_section(&s[..s.len() - 9]).is_err());
    }

    /// TESTING.md "Prove the check bites": a flipped byte is reported with
    /// its guest address, and nothing else is.
    #[test]
    fn a_flipped_byte_is_reported_with_its_guest_address() {
        let a = vec![0u8; 64 * PAGE];
        let mut b = a.clone();
        b[0x1_a123] ^= 0x40;
        let d = ram_diff(&a, &b).unwrap();
        assert_eq!(
            d,
            [PageDiff {
                gpa: 0x1_a000,
                first_byte: 0x123
            }]
        );
        assert_eq!(
            render_ram(&d, 10),
            "ram-differs 0x1a000 byte 291\nram-differing-pages 1\n"
        );
        assert_eq!(ram_diff(&a, &a).unwrap(), []);
        assert_eq!(render_ram(&[], 10), "ram-equal\n");
        assert!(ram_diff(&a, &b[..PAGE]).is_err());
    }

    #[test]
    fn guest_addresses_follow_the_q35_split() {
        let mib128 = 128 << 20;
        assert_eq!(gpa(0x198_a000, mib128), Ok(0x198_a000));
        assert!(gpa(mib128, mib128).is_err());
        // Just below the split size: all of it below 4 GiB.
        assert_eq!(gpa(0x9000_0000, 0xaff0_0000), Ok(0x9000_0000));
        // 8 GiB: 2 GiB low, the rest from 4 GiB.
        let gib8 = 8 << 30;
        assert_eq!(gpa(0x7fff_f000, gib8), Ok(0x7fff_f000));
        assert_eq!(gpa(0x8000_0000, gib8), Ok(0x1_0000_0000));
        assert_eq!(gpa(gib8 - 0x1000, gib8), Ok(0x2_7fff_f000));
        assert!(gpa(gib8, gib8).is_err());
    }

    #[test]
    fn file_diff_equals_the_slice_diff() {
        let dir = std::env::temp_dir().join(format!("bennu-oracle-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (pa, pb) = (dir.join("a"), dir.join("b"));
        let a = vec![0u8; 8 * PAGE];
        let mut b = a.clone();
        b[3 * PAGE + 7] = 1;
        b[7 * PAGE] = 2;
        std::fs::write(&pa, &a).unwrap();
        std::fs::write(&pb, &b).unwrap();
        assert_eq!(ram_diff_files(&pa, &pb).unwrap(), ram_diff(&a, &b).unwrap());
        std::fs::write(&pb, &b[..PAGE]).unwrap();
        assert!(
            ram_diff_files(&pa, &pb)
                .unwrap_err()
                .contains("sizes differ")
        );
        for p in [&pa, &pb] {
            std::fs::remove_file(p).unwrap();
        }
        std::fs::remove_dir(&dir).unwrap();
    }

    /// Shaped like analyze-migration.py's `-d state` output.
    const STATE: &str = r#"{
    "ram (1)": { "section sizes": { "ram0": "0x0000000008000000" } },
    "apic (6)": { "apicbase": "0xfee00d00", "isr": [ "0x00000000", "0x00000000" ] },
    "timer (2)": { "cpu_ticks_offset": "0x0000000043d1e0ca", "flag": true, "n": 12 }
}"#;

    #[test]
    fn flatten_names_every_scalar_by_path() {
        let f = flatten(STATE).unwrap();
        let keys: Vec<&str> = f.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "ram (1)/section sizes/ram0",
                "apic (6)/apicbase",
                "apic (6)/isr[0]",
                "apic (6)/isr[1]",
                "timer (2)/cpu_ticks_offset",
                "timer (2)/flag",
                "timer (2)/n"
            ]
        );
        assert_eq!(f[6].1, "12");
        assert!(flatten("{\"a\": 1").is_err());
        assert!(flatten("{} x").is_err());
    }

    /// A changed device field is reported by name; equal state is equal.
    #[test]
    fn a_changed_device_field_is_reported_by_name() {
        assert_eq!(dev_diff(STATE, STATE).unwrap(), []);
        let b = STATE.replace(
            r#""isr": [ "0x00000000", "0x00000000" ]"#,
            r#""isr": [ "0x00000000", "0x00000020" ]"#,
        );
        let d = dev_diff(STATE, &b).unwrap();
        assert_eq!(
            render_dev(&d),
            "dev-differs apic (6)/isr[1] 0x00000000 0x00000020\n"
        );
        let missing = STATE.replace(r#", "n": 12"#, "");
        let d = dev_diff(STATE, &missing).unwrap();
        assert_eq!(render_dev(&d), "dev-differs timer (2)/n 12 absent\n");
        let d = dev_diff(&missing, STATE).unwrap();
        assert_eq!(render_dev(&d), "dev-differs timer (2)/n absent 12\n");
    }

    #[test]
    fn sections_are_found_by_their_id_suffix() {
        assert_eq!(section_of("cpu (4)/env.tsc"), Some("cpu (4)"));
        assert_eq!(section_of("kvmclock (7)"), Some("kvmclock (7)"));
        assert_eq!(
            section_of("0000:00:02.0/virtio-net (30)/vq[0]"),
            Some("0000:00:02.0/virtio-net (30)")
        );
        assert_eq!(
            section_of("i8254 (20)/channels[0] (x)/a"),
            Some("i8254 (20)")
        );
        assert_eq!(section_of("no section/x"), None);
        assert_eq!(section_name("serial (22)"), "serial");
    }

    #[test]
    fn ignore_entries_name_one_field_with_a_reason() {
        let l = parse_ignore_list("# c\nglobalstate (41)/size | the length\n").unwrap();
        assert_eq!(l[0].path, "globalstate (41)/size");
        assert_eq!(l[0].reason, "the length");
        for bad in [
            "globalstate (41) | a whole section",
            "globalstate (41)/* | wildcard",
            "cpu (4)/env.tsc |",
            "cpu (4)/env.tsc",
            "x/y | no section id",
        ] {
            assert!(parse_ignore_list(bad).is_err(), "{bad}");
        }
        assert!(parse_ignore_list("a (1)/b | r\na (1)/b | r\n").is_err());
    }

    const CUT: &str = r#"{
    "timer (0)": { "cpu_ticks_offset": "0x1" },
    "cpu (4)": { "env.tsc": "0x10", "env.eip": "0x20" },
    "kvmclock (7)": { "clock": "0x30" },
    "globalstate (41)": { "size": "0x00000008" }
}"#;

    #[test]
    fn compare_counts_skips_ram_and_honours_the_list() {
        let resaved = CUT
            .replace("\"0x20\"", "\"0x21\"")
            .replace("0x00000008", "0x00000007")
            .replacen(
                '{',
                r#"{ "ram (1)": { "section sizes": { "pc.bios": "0x40000" } },"#,
                1,
            );
        let ignore = parse_ignore_list("globalstate (41)/size | why\n").unwrap();
        let c = dev_compare(CUT, &resaved, &ignore).unwrap();
        assert_eq!((c.sections, c.fields), (4, 5));
        assert_eq!(
            render_dev(&c.diffs),
            "dev-differs cpu (4)/env.eip 0x20 0x21\n"
        );
        assert_eq!(c.ignored.len(), 1);
        let r = render_compare(&c);
        assert!(r.starts_with("dev-compared sections 4 fields 5 "), "{r}");
        assert!(r.contains("dev-ignored globalstate (41)/size"), "{r}");
        // Vacuous without kvmclock (or cpu) on either side.
        let no_clock = CUT.replace(r#""kvmclock (7)": { "clock": "0x30" },"#, "");
        let e = dev_compare(CUT, &no_clock, &ignore).unwrap_err();
        assert!(e.contains("no 'kvmclock' section"), "{e}");
    }

    /// The `dev-field` plant's locator: a SECTION_FULL header by name,
    /// exactly once.
    #[test]
    fn section_fields_are_located_after_the_header() {
        let mut s = vec![0xaa, 0x04, 0, 0, 0, 22, 6];
        s.extend_from_slice(b"serial");
        s.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 3]);
        s.extend_from_slice(&[0x00, 0x0c, 1, 2, 3, 4, 5, 6, 7, 0x5a, 0x81, 0x7e]);
        let at = section_fields_at(&s, "serial").unwrap();
        assert_eq!(at, 1 + 6 + 6 + 8);
        assert_eq!(s[at + 9], 0x5a);
        assert!(section_fields_at(&s, "serial2").is_err());
        let mut twice = s.clone();
        twice.extend_from_slice(&s);
        assert!(
            section_fields_at(&twice, "serial")
                .unwrap_err()
                .contains("2 times")
        );
    }
}
