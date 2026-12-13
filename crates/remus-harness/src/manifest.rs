//! Rig manifest v2 (acceptance/FORMATS.md, "Rig manifest"): the static
//! description of one run, written by the rig before the client starts.
//! Version 1 (no `expect` lines) is still read.

use std::collections::BTreeSet;

use crate::text::{self, CLOCK, Doc, ParseError};

pub const MAGIC: &str = "remus-manifest";
pub const VERSION: u32 = 2;
/// Versions this reader accepts, oldest first.
const READS: [u32; 2] = [1, VERSION];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The run's nonce; the client must use the same one.
    pub nonce: u64,
    /// K: acknowledgements required before the kill, at least 1. With fewer
    /// the run proves nothing (INVALID).
    pub min_acks_before_kill: u64,
    /// Node serving first; the authority change (kill or fence) names it.
    pub primary: String,
    /// Nodes that may be promoted. Empty for an unprotected run.
    pub standbys: Vec<String>,
    /// (link, node): every link a node owns. The kill must take down all of
    /// the primary's links.
    pub links: Vec<(String, String)>,
    /// The named crash point the run kills at (`crash-point <name>`): the
    /// rig log must note it held at or before the kill.
    pub crash_point: Option<String>,
    /// The case's declared outcome; `None` means the implied one (exactly
    /// one standby promoted, only it emits, it is queried).
    pub expect: Option<Expect>,
}

/// A case's expected outcome (`expect` lines), declared before the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expect {
    /// The one promoted standby, or none.
    pub promoted: Option<String>,
    /// Nodes that deliver guest frames after the authority change; sorted,
    /// distinct. Empty for `none`.
    pub emitters: Vec<String>,
    /// The node queried and judged, or none.
    pub serving: Option<String>,
}

fn node_or_none(n: &Option<String>) -> &str {
    n.as_deref().unwrap_or("none")
}

/// `a b c`, or `none` for an empty list.
pub fn list_or_none(nodes: &[String]) -> String {
    if nodes.is_empty() {
        "none".into()
    } else {
        nodes.join(" ")
    }
}

impl Manifest {
    pub fn render(&self) -> String {
        let mut s = format!(
            "{MAGIC} {VERSION}\nclock {CLOCK}\nnonce {}\nmin-acks-before-kill {}\nprimary {}\n",
            text::fmt_nonce(self.nonce),
            self.min_acks_before_kill,
            self.primary
        );
        for n in &self.standbys {
            s.push_str(&format!("standby {n}\n"));
        }
        for (l, n) in &self.links {
            s.push_str(&format!("link {l} {n}\n"));
        }
        if let Some(c) = &self.crash_point {
            s.push_str(&format!("crash-point {c}\n"));
        }
        if let Some(e) = &self.expect {
            s.push_str(&format!(
                "expect promoted {}\nexpect emitters {}\nexpect serving {}\n",
                node_or_none(&e.promoted),
                list_or_none(&e.emitters),
                node_or_none(&e.serving)
            ));
        }
        s
    }

    pub fn links_of<'a>(&'a self, node: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.links
            .iter()
            .filter(move |(_, n)| n == node)
            .map(|(l, _)| l.as_str())
    }

    /// Every declared node: the primary, then the standbys.
    pub fn nodes(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.primary.as_str()).chain(self.standbys.iter().map(String::as_str))
    }

    pub fn parse(text: &str, file: &str) -> Result<Self, ParseError> {
        let (mut doc, version) = Doc::versioned(text, file, MAGIC, &READS)?;
        let (no, clock) = doc.keyed("clock")?;
        if clock != CLOCK {
            return Err(doc.err(
                no,
                format!("unsupported clock '{clock}' (only '{CLOCK}' is defined)"),
            ));
        }
        let (no, nonce) = doc.keyed("nonce")?;
        let nonce = text::parse_nonce(nonce).map_err(|e| doc.err(no, e))?;
        let (no, k) = doc.keyed("min-acks-before-kill")?;
        let k = text::parse_u64(k).map_err(|e| doc.err(no, e))?;
        if k == 0 {
            return Err(doc.err(no, "min-acks-before-kill must be at least 1"));
        }
        let (no, primary) = doc.keyed("primary")?;
        let primary = text::parse_name(primary).map_err(|e| doc.err(no, e))?;
        let mut m = Manifest {
            nonce,
            min_acks_before_kill: k,
            primary,
            standbys: vec![],
            links: vec![],
            crash_point: None,
            expect: None,
        };
        let mut nodes: BTreeSet<String> = [m.primary.clone()].into();
        let mut link_names = BTreeSet::new();
        // (line, value) per `expect` key, validated once every node is known.
        let mut expect: [Option<(usize, &str)>; 3] = [None; 3];
        while let Some((no, line)) = doc.next_line() {
            if let Some(p) = text::tokens(line, 2, false).filter(|p| p[0] == "standby") {
                let n = text::parse_name(p[1]).map_err(|e| doc.err(no, e))?;
                if !nodes.insert(n.clone()) {
                    return Err(doc.err(no, format!("node '{n}' declared twice")));
                }
                m.standbys.push(n);
            } else if let Some(p) = text::tokens(line, 3, false).filter(|p| p[0] == "link") {
                let l = text::parse_name(p[1]).map_err(|e| doc.err(no, e))?;
                let n = text::parse_name(p[2]).map_err(|e| doc.err(no, e))?;
                if !link_names.insert(l.clone()) {
                    return Err(doc.err(no, format!("link '{l}' declared twice")));
                }
                m.links.push((l, n));
            } else if let Some(p) = text::tokens(line, 2, false).filter(|p| p[0] == "crash-point") {
                let c = text::parse_name(p[1]).map_err(|e| doc.err(no, e))?;
                if m.crash_point.replace(c).is_some() {
                    return Err(doc.err(no, "crash-point given twice"));
                }
            } else if let Some(p) = text::tokens(line, 3, true).filter(|p| p[0] == "expect")
                && version >= 2
            {
                let slot = match p[1] {
                    "promoted" => 0,
                    "emitters" => 1,
                    "serving" => 2,
                    other => {
                        return Err(doc.err(no, format!("unknown 'expect {other}'")));
                    }
                };
                if expect[slot].replace((no, p[2])).is_some() {
                    return Err(doc.err(no, format!("'expect {}' given twice", p[1])));
                }
            } else {
                let expect = if version >= 2 { ", 'expect ...'" } else { "" };
                return Err(doc.err(
                    no,
                    format!("expected 'standby <node>', 'link <link> <node>', 'crash-point <name>'{expect}, found '{line}'"),
                ));
            }
        }
        let end = text.lines().count();
        if let Some((l, n)) = m.links.iter().find(|(_, n)| !nodes.contains(n)) {
            return Err(doc.err(end, format!("link '{l}' names undeclared node '{n}'")));
        }
        if m.links_of(&m.primary).next().is_none() {
            return Err(doc.err(
                end,
                format!(
                    "primary '{}' has no link; the kill could not be verified",
                    m.primary
                ),
            ));
        }
        m.expect = match expect {
            [None, None, None] => None,
            [Some(p), Some(e), Some(s)] => {
                Some(parse_expect(&m, &nodes, p, e, s).map_err(|(no, msg)| doc.err(no, msg))?)
            }
            _ => {
                return Err(doc.err(
                    end,
                    "'expect promoted', 'expect emitters' and 'expect serving' go together",
                ));
            }
        };
        Ok(m)
    }
}

type Line<'a> = (usize, &'a str);

/// The `expect` values, checked against the declared nodes.
fn parse_expect(
    m: &Manifest,
    nodes: &BTreeSet<String>,
    promoted: Line,
    emitters: Line,
    serving: Line,
) -> Result<Expect, (usize, String)> {
    let declared = |(no, s): Line| -> Result<Option<String>, (usize, String)> {
        if s == "none" {
            return Ok(None);
        }
        let n = text::parse_name(s).map_err(|e| (no, e))?;
        if !nodes.contains(&n) {
            return Err((no, format!("'{n}' is not a declared node")));
        }
        Ok(Some(n))
    };
    let p = declared(promoted)?;
    if let Some(n) = p.as_ref().filter(|n| !m.standbys.contains(n)) {
        return Err((
            promoted.0,
            format!("expected promoted '{n}' is not a standby"),
        ));
    }
    let mut emit = Vec::new();
    if emitters.1 != "none" {
        for s in emitters.1.split(' ') {
            emit.push(
                declared((emitters.0, s))?
                    .ok_or((emitters.0, "'none' in a node list".to_string()))?,
            );
        }
    }
    emit.sort();
    if emit.windows(2).any(|w| w[0] == w[1]) {
        return Err((emitters.0, "a node listed twice".into()));
    }
    Ok(Expect {
        promoted: p,
        emitters: emit,
        serving: declared(serving)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        Manifest {
            nonce: 0x1234,
            min_acks_before_kill: 5,
            primary: "primary".into(),
            standbys: vec!["standby".into()],
            links: vec![
                ("primary-up".into(), "primary".into()),
                ("primary-repl".into(), "primary".into()),
                ("standby-up".into(), "standby".into()),
            ],
            crash_point: None,
            expect: None,
        }
    }

    #[test]
    fn round_trips() {
        let m = sample();
        assert_eq!(Manifest::parse(&m.render(), "m").unwrap(), m);
        let crash = Manifest {
            crash_point: Some("after-commit".into()),
            ..m.clone()
        };
        assert_eq!(Manifest::parse(&crash.render(), "m").unwrap(), crash);
        let twice = format!("{}crash-point mid-cut\n", crash.render());
        assert!(
            Manifest::parse(&twice, "m")
                .unwrap_err()
                .msg
                .contains("twice")
        );
        let unprotected = Manifest {
            standbys: vec![],
            links: vec![("primary-up".into(), "primary".into())],
            ..m
        };
        assert_eq!(
            Manifest::parse(&unprotected.render(), "m").unwrap(),
            unprotected
        );
    }

    #[test]
    fn rejects_unverifiable_manifests() {
        let e = |m: Manifest| Manifest::parse(&m.render(), "m").unwrap_err().msg;
        assert!(
            e(Manifest {
                min_acks_before_kill: 0,
                ..sample()
            })
            .contains("at least 1")
        );
        assert!(
            e(Manifest {
                links: vec![("standby-up".into(), "standby".into())],
                ..sample()
            })
            .contains("has no link")
        );
        assert!(
            e(Manifest {
                links: vec![("x".into(), "ghost".into())],
                ..sample()
            })
            .contains("undeclared node 'ghost'")
        );
        assert!(
            e(Manifest {
                standbys: vec!["primary".into()],
                ..sample()
            })
            .contains("declared twice")
        );
    }

    #[test]
    fn expected_outcome_round_trips_and_is_checked() {
        let m = Manifest {
            expect: Some(Expect {
                promoted: Some("standby".into()),
                emitters: vec!["primary".into(), "standby".into()],
                serving: None,
            }),
            ..sample()
        };
        let text = m.render();
        assert!(text.contains("expect emitters primary standby\nexpect serving none\n"));
        assert_eq!(Manifest::parse(&text, "m").unwrap(), m);
        // Version 1 is read, without expect lines.
        let v1 = sample()
            .render()
            .replacen("remus-manifest 2", "remus-manifest 1", 1);
        assert_eq!(Manifest::parse(&v1, "m").unwrap(), sample());
        let v1_expect = text.replacen("remus-manifest 2", "remus-manifest 1", 1);
        assert!(Manifest::parse(&v1_expect, "m").is_err());
        let e = |from: &str, to: &str| {
            Manifest::parse(&text.replacen(from, to, 1), "m")
                .unwrap_err()
                .msg
        };
        assert!(e("expect serving none\n", "").contains("go together"));
        assert!(e("promoted standby", "promoted primary").contains("not a standby"));
        assert!(e("serving none", "serving ghost").contains("not a declared node"));
        assert!(e("primary standby", "standby standby").contains("twice"));
        assert!(e("primary standby", "none standby").contains("'none'"));
        assert!(e("expect serving", "expect owner").contains("unknown"));
    }
}
