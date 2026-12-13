//! Rig manifest v1 (acceptance/FORMATS.md, "Rig manifest"): the static
//! description of one run, written by the rig before the client starts.

use std::collections::BTreeSet;

use crate::text::{self, CLOCK, Doc, ParseError};

pub const MAGIC: &str = "remus-manifest";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The run's nonce; the client must use the same one.
    pub nonce: u64,
    /// K: acknowledgements required before the kill, at least 1. With fewer
    /// the run proves nothing (INVALID).
    pub min_acks_before_kill: u64,
    /// Node killed during the run.
    pub primary: String,
    /// Nodes that may be promoted. Empty for an unprotected run.
    pub standbys: Vec<String>,
    /// (link, node): every link a node owns. The kill must take down all of
    /// the primary's links.
    pub links: Vec<(String, String)>,
    /// The named crash point the run kills at (`crash-point <name>`): the
    /// rig log must note it held at or before the kill.
    pub crash_point: Option<String>,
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
        s
    }

    pub fn links_of<'a>(&'a self, node: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.links
            .iter()
            .filter(move |(_, n)| n == node)
            .map(|(l, _)| l.as_str())
    }

    pub fn parse(text: &str, file: &str) -> Result<Self, ParseError> {
        let mut doc = Doc::new(text, file, MAGIC, VERSION)?;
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
        };
        let mut nodes: BTreeSet<String> = [m.primary.clone()].into();
        let mut link_names = BTreeSet::new();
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
            } else {
                return Err(doc.err(
                    no,
                    format!("expected 'standby <node>', 'link <link> <node>' or 'crash-point <name>', found '{line}'"),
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
        Ok(m)
    }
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
}
