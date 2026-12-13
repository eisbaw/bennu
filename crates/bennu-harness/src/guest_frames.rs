//! Guest frames v1 (acceptance/FORMATS.md, "Guest frames"): every frame
//! with the guest's source MAC that the switch-side captures saw entering
//! the switch, by link. The rig writes it after the captures stopped; the
//! checker derives from it, with the rig log's cut windows, which node
//! emitted and which frames were delivered. Pure.

use std::collections::BTreeSet;

use crate::text::{self, CLOCK, Doc, ParseError};

pub const MAGIC: &str = "bennu-guest-frames";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// IPv4 to the client: a reply (or a retransmit of one).
    Reply,
    /// Anything else: ARP, RARP, chatter.
    Other,
}

impl FrameKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FrameKind::Reply => "reply",
            FrameKind::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestFrame {
    pub t: u64,
    pub link: String,
    pub kind: FrameKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestFrames {
    /// Stamped before the captures were stopped: every frame up to it is
    /// in the file.
    pub until: u64,
    /// (link, node) of every captured link; links are unique.
    pub captured: Vec<(String, String)>,
    /// In time order.
    pub frames: Vec<GuestFrame>,
}

impl GuestFrames {
    pub fn render(&self) -> String {
        let mut s = format!("{MAGIC} {VERSION}\nclock {CLOCK}\nuntil {}\n", self.until);
        for (link, node) in &self.captured {
            s.push_str(&format!("captured {link} {node}\n"));
        }
        for f in &self.frames {
            s.push_str(&format!("{} {} {}\n", f.t, f.link, f.kind.as_str()));
        }
        s
    }

    /// The node whose link carried a frame. Every frame names a captured
    /// link (checked by [`GuestFrames::parse`]).
    pub fn node_of(&self, link: &str) -> &str {
        self.captured
            .iter()
            .find(|(l, _)| l == link)
            .map(|(_, n)| n.as_str())
            .expect("parse checks that every frame names a captured link")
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
        let (no, until) = doc.keyed("until")?;
        let until = text::parse_u64(until).map_err(|e| doc.err(no, e))?;
        let mut captured = Vec::new();
        let mut links = BTreeSet::new();
        while let Some(p) = doc
            .peek()
            .and_then(|l| text::tokens(l, 3, false))
            .filter(|p| p[0] == "captured")
        {
            let (no, _) = doc.next_line().expect("peeked");
            let link = text::parse_name(p[1]).map_err(|e| doc.err(no, e))?;
            let node = text::parse_name(p[2]).map_err(|e| doc.err(no, e))?;
            if !links.insert(link.clone()) {
                return Err(doc.err(no, format!("link '{link}' captured twice")));
            }
            captured.push((link, node));
        }
        if captured.is_empty() {
            return Err(doc.err(3, "no 'captured <link> <node>' line"));
        }
        let mut frames: Vec<GuestFrame> = Vec::new();
        while let Some((no, line)) = doc.next_line() {
            let p = text::tokens(line, 3, false).ok_or_else(|| {
                doc.err(
                    no,
                    format!("expected '<t> <link> reply|other', found '{line}'"),
                )
            })?;
            let t = text::parse_u64(p[0]).map_err(|e| doc.err(no, format!("timestamp: {e}")))?;
            if !links.contains(p[1]) {
                return Err(doc.err(
                    no,
                    format!("frame on link '{}', which is not captured", p[1]),
                ));
            }
            let kind = match p[2] {
                "reply" => FrameKind::Reply,
                "other" => FrameKind::Other,
                k => return Err(doc.err(no, format!("frame kind '{k}', not reply or other"))),
            };
            if let Some(prev) = frames.last().filter(|f| f.t > t) {
                return Err(doc.err(
                    no,
                    format!("frame at {t} is before the previous one at {}", prev.t),
                ));
            }
            frames.push(GuestFrame {
                t,
                link: p[1].to_string(),
                kind,
            });
        }
        Ok(GuestFrames {
            until,
            captured,
            frames,
        })
    }
}

/// Evidence that two nodes emitted the guest's frames at the same time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoEmitters {
    /// `a` emitted at `a_t1`, then `b` at `b_t`, then `a` again at `a_t2`.
    pub a: String,
    pub b: String,
    pub a_t1: u64,
    pub b_t: u64,
    pub a_t2: u64,
}

/// PRD invariant 4: the first time a node emits again after another node
/// emitted since its own previous frame (A, B, A), over `(t, node)` in
/// time order. A single handover (A, then B) is not flagged.
pub fn two_emitters<'a>(frames: impl IntoIterator<Item = (u64, &'a str)>) -> Option<TwoEmitters> {
    // Last frame time of each node that has emitted, and the current
    // node with the first time of its run.
    let mut last: Vec<(&str, u64)> = Vec::new();
    let mut current: Option<(&str, u64)> = None;
    for (t, node) in frames {
        match current {
            Some((n, _)) if n == node => {}
            Some((n, run_start)) => {
                if let Some(&(_, a_t1)) = last.iter().find(|(m, _)| *m == node) {
                    return Some(TwoEmitters {
                        a: node.to_string(),
                        b: n.to_string(),
                        a_t1,
                        b_t: run_start,
                        a_t2: t,
                    });
                }
                current = Some((node, t));
            }
            None => current = Some((node, t)),
        }
        match last.iter_mut().find(|(m, _)| *m == node) {
            Some(e) => e.1 = t,
            None => last.push((node, t)),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> GuestFrames {
        GuestFrames {
            until: 90,
            captured: vec![
                ("primary-up".into(), "primary".into()),
                ("standby-up".into(), "standby".into()),
            ],
            frames: vec![
                GuestFrame {
                    t: 10,
                    link: "primary-up".into(),
                    kind: FrameKind::Reply,
                },
                GuestFrame {
                    t: 10,
                    link: "standby-up".into(),
                    kind: FrameKind::Other,
                },
            ],
        }
    }

    #[test]
    fn round_trips() {
        let g = sample();
        assert_eq!(GuestFrames::parse(&g.render(), "g").unwrap(), g);
        assert_eq!(g.node_of("standby-up"), "standby");
        let none = GuestFrames {
            frames: vec![],
            ..g
        };
        assert_eq!(GuestFrames::parse(&none.render(), "g").unwrap(), none);
    }

    #[test]
    fn rejects_malformed_files() {
        let text = sample().render();
        let e = |from: &str, to: &str| {
            GuestFrames::parse(&text.replacen(from, to, 1), "g")
                .unwrap_err()
                .to_string()
        };
        assert!(e("10 standby-up", "9 standby-up").contains("before the previous"));
        assert!(e("10 standby-up", "10 client-up").contains("not captured"));
        assert!(e("other\n", "rarp\n").contains("not reply or other"));
        assert!(e("captured standby-up", "captured primary-up").contains("twice"));
        assert!(e("until 90\n", "").contains("'until"));
        let no_links = "bennu-guest-frames 1\nclock realtime\nuntil 1\n";
        assert!(
            GuestFrames::parse(no_links, "g")
                .unwrap_err()
                .msg
                .contains("no 'captured")
        );
    }

    #[test]
    fn two_emitters_needs_a_return() {
        let f = |v: &[(u64, &'static str)]| two_emitters(v.iter().copied());
        assert_eq!(f(&[(1, "p"), (2, "p"), (3, "s"), (4, "s")]), None);
        assert_eq!(f(&[]), None);
        assert_eq!(
            f(&[(1, "p"), (2, "p"), (4, "s"), (5, "s"), (7, "p")]),
            Some(TwoEmitters {
                a: "p".into(),
                b: "s".into(),
                a_t1: 2,
                b_t: 4,
                a_t2: 7
            })
        );
        // A late standby frame after the primary took over again names
        // the standby as the one that returned.
        assert_eq!(f(&[(1, "s"), (2, "p"), (3, "s")]).unwrap().a, "s");
    }
}
