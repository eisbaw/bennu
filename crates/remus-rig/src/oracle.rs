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
//! Known gaps (not checked here): there is no ignore-list yet (kvmclock/TSC fields differ between
//! any two cuts, so compare device state only between captures of the same
//! cut); a device-only load writes one guest page (kvmclock, 0x198a000 on
//! the reference guest), so compare a standby's RAM before it loads.

use std::path::Path;
use std::process::Command;

use crate::delta::PAGE;

/// q35 puts guest RAM below 4 GiB up to this size (`pc_q35.c`: lowmem is
/// 0xb0000000 for guests smaller than that, else 2 GiB); the rest goes
/// above 4 GiB. Only the first case is modelled.
const Q35_LOWMEM: u64 = 0xb000_0000;

/// Guest physical address of byte `offset` of the main RAM block of a q35
/// guest with `ram_size` bytes. The RAM file starts at guest address 0 and
/// is contiguous only while all of it fits below 4 GiB.
pub fn gpa(offset: u64, ram_size: u64) -> Result<u64, String> {
    if ram_size >= Q35_LOWMEM {
        return Err(format!(
            "RAM of {ram_size:#x} bytes is split around 4 GiB on q35; the oracle maps only RAM below {Q35_LOWMEM:#x}"
        ));
    }
    if offset >= ram_size {
        return Err(format!("offset {offset:#x} is past RAM ({ram_size:#x})"));
    }
    Ok(offset)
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
    let a = flatten(a_json)?;
    let b = flatten(b_json)?;
    let bmap: std::collections::HashMap<&str, &str> =
        b.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let amap: std::collections::HashMap<&str, &str> =
        a.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut out = Vec::new();
    for (k, v) in &a {
        match bmap.get(k.as_str()) {
            Some(w) if w == v => {}
            w => out.push(FieldDiff {
                path: k.clone(),
                a: Some(v.clone()),
                b: w.map(|s| s.to_string()),
            }),
        }
    }
    for (k, v) in &b {
        if !amap.contains_key(k.as_str()) {
            out.push(FieldDiff {
                path: k.clone(),
                a: None,
                b: Some(v.clone()),
            });
        }
    }
    Ok(out)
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

/// The records of an `x-remus-cut` blocks section: `(name, offset of the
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
    fn guest_addresses_only_below_the_q35_split() {
        let mib128 = 128 << 20;
        assert_eq!(gpa(0x198_a000, mib128), Ok(0x198_a000));
        assert!(gpa(mib128, mib128).is_err());
        let e = gpa(0, 4 << 30).unwrap_err();
        assert!(e.contains("split around 4 GiB"), "{e}");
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
}
