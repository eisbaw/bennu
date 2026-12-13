//! Shared lexical rules of the line-oriented evidence formats
//! (acceptance/FORMATS.md, "Common rules"). Pure: no IO.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// The only clock defined: CLOCK_REALTIME in ns since the Unix epoch. One
/// shared clock is what makes client and rig timestamps comparable; it is
/// named in every timestamped file so a later clock cannot be mixed in
/// silently.
pub const CLOCK: &str = "realtime";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub file: String,
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.msg)
    }
}

impl std::error::Error for ParseError {}

/// A document split into numbered lines after its header was checked.
pub struct Doc<'a> {
    file: &'a str,
    lines: Vec<(usize, &'a str)>,
    pos: usize,
}

impl<'a> Doc<'a> {
    /// Check the `<magic> <version>` header and the lexical rules: every line
    /// non-empty and newline-terminated (a missing final newline means a
    /// truncated write).
    pub fn new(
        text: &'a str,
        file: &'a str,
        magic: &str,
        version: u32,
    ) -> Result<Self, ParseError> {
        Self::versioned(text, file, magic, &[version]).map(|(doc, _)| doc)
    }

    /// [`Doc::new`] for a format whose reader accepts several versions
    /// (the newest last; named in a missing-header error). Returns the
    /// version found.
    pub fn versioned(
        text: &'a str,
        file: &'a str,
        magic: &str,
        versions: &[u32],
    ) -> Result<(Self, u32), ParseError> {
        let newest = *versions.last().expect("at least one version");
        let err = |line, msg: String| ParseError {
            file: file.to_string(),
            line,
            msg,
        };
        if text.is_empty() {
            return Err(err(
                1,
                format!("empty file, expected header '{magic} {newest}'"),
            ));
        }
        let mut lines: Vec<(usize, &str)> = text
            .split('\n')
            .enumerate()
            .map(|(i, l)| (i + 1, l))
            .collect();
        let (last_no, last) = lines.pop().expect("split yields at least one item");
        if !last.is_empty() {
            return Err(err(
                last_no,
                "last line is not newline-terminated (truncated write?)".into(),
            ));
        }
        for &(no, l) in &lines {
            if l.is_empty() {
                return Err(err(no, "empty line".into()));
            }
            if l.contains('\r') {
                return Err(err(no, "carriage return in line".into()));
            }
        }
        let (_, header) = lines[0];
        let found = versions
            .iter()
            .copied()
            .find(|v| header == format!("{magic} {v}"));
        let Some(version) = found else {
            let reads: Vec<String> = versions.iter().map(u32::to_string).collect();
            let msg = match header.split_once(' ') {
                Some((m, v)) if m == magic => format!(
                    "unsupported {magic} version {v} (this checker reads {})",
                    reads.join(", ")
                ),
                _ => format!("expected header '{magic} {newest}', found '{header}'"),
            };
            return Err(err(1, msg));
        };
        Ok((
            Doc {
                file,
                lines,
                pos: 1,
            },
            version,
        ))
    }

    pub fn file(&self) -> &str {
        self.file
    }

    /// The next line and its number, if any.
    pub fn next_line(&mut self) -> Option<(usize, &'a str)> {
        let l = self.lines.get(self.pos).copied();
        self.pos += 1;
        l
    }

    pub fn peek(&self) -> Option<&'a str> {
        self.lines.get(self.pos).map(|&(_, l)| l)
    }

    pub fn err(&self, line: usize, msg: impl Into<String>) -> ParseError {
        ParseError {
            file: self.file.to_string(),
            line,
            msg: msg.into(),
        }
    }

    /// Consume a `<key> <value>` line with a fixed key; return the value.
    pub fn keyed(&mut self, key: &str) -> Result<(usize, &'a str), ParseError> {
        let end = self.lines.last().map_or(1, |&(n, _)| n + 1);
        let (no, line) = self
            .next_line()
            .ok_or_else(|| self.err(end, format!("missing '{key}' line")))?;
        match line.split_once(' ') {
            Some((k, v)) if k == key && !v.is_empty() => Ok((no, v)),
            _ => Err(self.err(no, format!("expected '{key} <value>', found '{line}'"))),
        }
    }
}

/// Split a line into exactly `n` single-space-separated tokens, the last of
/// which may contain spaces when `rest` is set.
pub fn tokens(line: &str, n: usize, rest: bool) -> Option<Vec<&str>> {
    let parts: Vec<&str> = if rest {
        line.splitn(n, ' ').collect()
    } else {
        line.split(' ').collect()
    };
    (parts.len() == n && parts.iter().all(|p| !p.is_empty())).then_some(parts)
}

/// 16 lowercase hex digits.
pub fn parse_nonce(s: &str) -> Result<u64, String> {
    parse_hex(s, 16).map_err(|e| format!("nonce: {e}"))
}

pub fn fmt_nonce(n: u64) -> String {
    format!("{n:016x}")
}

/// 8 lowercase hex digits.
pub fn parse_checksum(s: &str) -> Result<u32, String> {
    parse_hex(s, 8)
        .map(|v| v as u32)
        .map_err(|e| format!("checksum: {e}"))
}

pub fn fmt_checksum(c: u32) -> String {
    format!("{c:08x}")
}

fn parse_hex(s: &str, digits: usize) -> Result<u64, String> {
    if s.len() != digits || !s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(format!("'{s}' is not {digits} lowercase hex digits"));
    }
    u64::from_str_radix(s, 16).map_err(|e| e.to_string())
}

/// Unsigned decimal without sign or leading zeros (except "0").
pub fn parse_u64(s: &str) -> Result<u64, String> {
    let canonical =
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    if !canonical {
        return Err(format!("'{s}' is not an unsigned decimal"));
    }
    s.parse().map_err(|e| format!("'{s}': {e}"))
}

/// Node and link names: `[a-z0-9][a-z0-9-]*`.
pub fn parse_name(s: &str) -> Result<String, String> {
    let ok = s
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(s.to_string())
    } else {
        Err(format!("'{s}' is not a name ([a-z0-9][a-z0-9-]*)"))
    }
}

/// Free text at the end of a line: newlines and carriage returns become
/// spaces so the text can never start a new line.
pub fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// A broken consistency rule of an evidence file: the rule's stable name
/// (listed in acceptance/FORMATS.md), the line, and what was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} line {}: {}", self.rule, self.line, self.msg)
    }
}

/// Current CLOCK_REALTIME in ns since the Unix epoch.
pub fn now_ns() -> u64 {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before 1970");
    u64::try_from(d.as_nanos()).expect("ns timestamp overflows u64 (year 2554)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_lexical_rules() {
        assert!(Doc::new("m 1\nx\n", "f", "m", 1).is_ok());
        let e = |t: &str| Doc::new(t, "f", "m", 1).err().unwrap();
        assert_eq!(e("").msg, "empty file, expected header 'm 1'");
        assert!(e("m 2\n").msg.contains("unsupported m version 2"));
        assert!(e("other 1\n").msg.contains("expected header 'm 1'"));
        let t = e("m 1\nx");
        assert_eq!((t.line, t.msg.contains("truncated")), (2, true));
        assert_eq!(e("m 1\n\nx\n").line, 2);
        assert!(e("m 1\nx\r\n").msg.contains("carriage return"));
    }

    #[test]
    fn scalars_are_canonical() {
        assert_eq!(parse_nonce("00000000000000ff"), Ok(255));
        assert!(parse_nonce("00000000000000FF").is_err());
        assert!(parse_nonce("ff").is_err());
        assert_eq!(parse_checksum(&fmt_checksum(0xdeadbeef)), Ok(0xdeadbeef));
        assert_eq!(parse_u64("0"), Ok(0));
        assert!(parse_u64("01").is_err());
        assert!(parse_u64("+1").is_err());
        assert!(parse_u64("").is_err());
        assert!(parse_name("primary-1").is_ok());
        assert!(parse_name("-x").is_err());
        assert!(parse_name("Primary").is_err());
        assert_eq!(one_line("a\nb\rc"), "a b c");
    }

    #[test]
    fn tokens_split_exactly() {
        assert_eq!(tokens("a b c", 3, false), Some(vec!["a", "b", "c"]));
        assert_eq!(tokens("a b c d", 3, true), Some(vec!["a", "b", "c d"]));
        assert_eq!(tokens("a b", 3, false), None);
        assert_eq!(tokens("a  b", 3, false), None);
    }
}
