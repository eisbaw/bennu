//! Capture summary: which node emitted which guest frames, from the
//! per-link switch captures. Pure.
//!
//! Attribution is by capture point, not by frame content: a frame captured
//! on link `<node>-<segment>` entering the switch was emitted by `<node>`.
//! A "guest frame" is one whose source MAC is the guest's; the guest keeps
//! its MAC on either node, so only the capture point tells them apart.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::Ipv4Addr;

use bennu_harness::guest_frames::{self, FrameKind, GuestFrame, GuestFrames};

use crate::pcap::{self, Frame};

/// A frame attributed to the node whose link carried it into the switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub t: u64,
    pub node: String,
    pub link: String,
    pub headers: pcap::Headers,
}

/// Merge per-link captures into one time-ordered list. `node_of` maps a
/// link to its node; an unknown link is an error (a capture the summary
/// cannot attribute must not be silently dropped).
pub fn attribute(
    captures: &[(String, Vec<Frame>)],
    node_of: impl Fn(&str) -> Option<&'static str>,
) -> Result<Vec<Seen>, String> {
    let mut seen = Vec::new();
    for (link, frames) in captures {
        let node = node_of(link).ok_or_else(|| format!("capture of unknown link '{link}'"))?;
        for f in frames {
            // Runt frames (< Ethernet header) carry no attribution.
            if let Some(headers) = pcap::headers(&f.data) {
                seen.push(Seen {
                    t: f.t,
                    node: node.to_string(),
                    link: link.clone(),
                    headers,
                });
            }
        }
    }
    // Stable: frames with equal stamps keep their per-link order.
    seen.sort_by_key(|s| s.t);
    Ok(seen)
}

fn guest<'a>(seen: &'a [Seen], mac: [u8; 6]) -> impl Iterator<Item = &'a Seen> + 'a {
    seen.iter().filter(move |s| s.headers.src_mac == mac)
}

/// Guest frames `node` emitted at or after `t`.
pub fn emitted_after(seen: &[Seen], mac: [u8; 6], node: &str, t: u64) -> u64 {
    guest(seen, mac)
        .filter(|s| s.node == node && s.t >= t)
        .count() as u64
}

pub use bennu_harness::guest_frames::TwoEmitters;

/// PRD invariant 4: at most one node emits guest traffic at any time.
///
/// Flagged when a node emits guest frames again after another node has
/// started emitting them: the emitting node changes more than once in
/// a direction that returns (A, B, A). A single handover (A then B, as in
/// a failover or a migration) is not flagged. Known limit: a deliberate
/// migration back to A is indistinguishable and would be flagged; no
/// scenario does that yet. The checker applies the same rule to the
/// delivered frames only (`two-emitters`); this sees every captured one.
pub fn two_emitters(seen: &[Seen], mac: [u8; 6]) -> Option<TwoEmitters> {
    guest_frames::two_emitters(guest(seen, mac).map(|s| (s.t, s.node.as_str())))
}

/// The guest frames evidence (acceptance/FORMATS.md, "Guest frames"):
/// `links` captured up to `until`, those of `nodes` listed, and every
/// guest frame on them. A guest frame on a link of another node is an
/// error: the manifest would not know its emitter.
pub fn guest_frames(
    seen: &[Seen],
    mac: [u8; 6],
    client: Ipv4Addr,
    until: u64,
    links: &[String],
    nodes: &[&str],
) -> Result<GuestFrames, String> {
    let captured: Vec<(String, String)> = links
        .iter()
        .filter_map(|l| {
            let node = crate::topology::node_of(l)?;
            nodes.contains(&node).then(|| (l.clone(), node.to_string()))
        })
        .collect();
    let mut frames = Vec::new();
    for s in guest(seen, mac) {
        if !captured.iter().any(|(l, _)| *l == s.link) {
            return Err(format!(
                "guest frame at {} on {}, a link of no listed node ({nodes:?})",
                s.t, s.link
            ));
        }
        let reply = s.headers.ipv4.is_some_and(|(_, dst)| dst == client);
        frames.push(GuestFrame {
            t: s.t,
            link: s.link.clone(),
            kind: if reply {
                FrameKind::Reply
            } else {
                FrameKind::Other
            },
        });
    }
    Ok(GuestFrames {
        until,
        captured,
        frames,
    })
}

/// Time of `node`'s first RARP (QEMU's announce-self) at or after
/// `since`: the rig's evidence that the node promoted itself
/// (`promoted <node> rarp <t>`), never the node's own report.
pub fn first_rarp(seen: &[Seen], mac: [u8; 6], node: &str, since: u64) -> Option<u64> {
    guest(seen, mac)
        .find(|s| s.node == node && s.t >= since && s.headers.ethertype == ETHERTYPE_RARP)
        .map(|s| s.t)
}

/// Per-node counts of guest frames and their time span, for humans.
pub fn render_summary(seen: &[Seen], mac: [u8; 6]) -> String {
    let mut per: BTreeMap<(&str, &str), (u64, u64, u64)> = BTreeMap::new();
    for s in seen {
        let e = per
            .entry((s.node.as_str(), s.link.as_str()))
            .or_insert((0, 0, u64::MAX));
        e.0 += 1;
        if s.headers.src_mac == mac {
            e.1 += 1;
            e.2 = e.2.min(s.t);
        }
    }
    let mut out = String::from("# node link frames guest-frames first-guest-t\n");
    for ((node, link), (n, g, first)) in per {
        let first = if g == 0 {
            "-".to_string()
        } else {
            first.to_string()
        };
        let _ = writeln!(out, "{node} {link} {n} {g} {first}");
    }
    match two_emitters(seen, mac) {
        None => out.push_str("two-emitters none\n"),
        Some(e) => {
            let _ = writeln!(
                out,
                "two-emitters {} {} {} {} {}",
                e.a, e.b, e.a_t1, e.b_t, e.a_t2
            );
        }
    }
    out
}

/// Time of the last guest frame `node` sent to `client`: with
/// [`Takeover::first_reply_t`] of the next node, the gap in service.
pub fn last_reply(seen: &[Seen], mac: [u8; 6], client: Ipv4Addr, node: &str) -> Option<u64> {
    guest(seen, mac)
        .filter(|s| s.node == node && s.headers.ipv4.is_some_and(|(_, dst)| dst == client))
        .map(|s| s.t)
        .last()
}

const ETHERTYPE_ARP: u16 = 0x0806;
/// QEMU's announce-self frame (net/announce.c).
const ETHERTYPE_RARP: u16 = 0x8035;

/// How the guest's traffic moved to a node that started emitting it after
/// `since` (e.g. a migration target): what that node emitted before its
/// first reply to the client (the frames that let the switch relearn the
/// guest's MAC), and replies to the client from any other node once it
/// had started.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Takeover {
    /// RARP frames (QEMU's announce-self) before the first reply.
    pub rarp_before_reply: u64,
    /// RARP frames after `since`, before the first reply or not.
    pub rarp: u64,
    /// ARP frames (e.g. the guest's gratuitous ARP) before the first reply.
    pub arp_before_reply: u64,
    /// Other guest frames, not to the client, before the first reply.
    pub other_before_reply: u64,
    /// Time of the node's first guest frame after `since`, if any.
    pub first_frame_t: Option<u64>,
    /// Time of the node's first reply to the client after `since`.
    pub first_reply_t: Option<u64>,
    /// Replies to the client from the node after `since`.
    pub replies: u64,
    /// Replies to the client from any other node at or after the node's
    /// first frame (none at all if the node never emitted).
    pub replies_from_others: u64,
}

/// The [`Takeover`] of `node` after `since`. A "reply" is any IPv4 frame
/// from the guest's MAC to `client`; the first one may be the guest's
/// own TCP retransmit rather than an answer to the client, and it teaches
/// the switch the new port just as an announce would.
pub fn takeover(seen: &[Seen], mac: [u8; 6], client: Ipv4Addr, node: &str, since: u64) -> Takeover {
    let mut t = Takeover::default();
    for s in guest(seen, mac).filter(|s| s.t >= since) {
        let to_client = s.headers.ipv4.is_some_and(|(_, dst)| dst == client);
        if s.node != node {
            if t.first_frame_t.is_some() {
                t.replies_from_others += u64::from(to_client);
            }
            continue;
        }
        t.first_frame_t.get_or_insert(s.t);
        t.rarp += u64::from(s.headers.ethertype == ETHERTYPE_RARP);
        if to_client {
            t.replies += 1;
            t.first_reply_t.get_or_insert(s.t);
        } else if t.first_reply_t.is_none() {
            match s.headers.ethertype {
                ETHERTYPE_RARP => t.rarp_before_reply += 1,
                ETHERTYPE_ARP => t.arp_before_reply += 1,
                _ => t.other_before_reply += 1,
            }
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcap::tests::udp;
    use crate::topology::{CLIENT_IP, GUEST_IP, GUEST_MAC, PRIMARY, STANDBY, node_of};

    const NODE_MAC: [u8; 6] = [2, 0, 0, 0, 0, 9];

    fn frames(spec: &[(u64, [u8; 6], Ipv4Addr)]) -> Vec<Frame> {
        spec.iter()
            .map(|&(t, mac, dst)| Frame {
                t,
                data: udp(mac, GUEST_IP, dst, b"x"),
            })
            .collect()
    }

    fn seen(p: &[u64], s: &[u64]) -> Vec<Seen> {
        let f = |ts: &[u64]| {
            frames(
                &ts.iter()
                    .map(|&t| (t, GUEST_MAC, CLIENT_IP))
                    .collect::<Vec<_>>(),
            )
        };
        attribute(
            &[("primary-up".into(), f(p)), ("standby-up".into(), f(s))],
            node_of,
        )
        .unwrap()
    }

    #[test]
    fn attributes_by_capture_point() {
        let s = seen(&[10, 30], &[20]);
        let nodes: Vec<_> = s.iter().map(|x| (x.t, x.node.as_str())).collect();
        assert_eq!(nodes, [(10, "primary"), (20, "standby"), (30, "primary")]);
        assert!(attribute(&[("nowhere".into(), vec![])], node_of).is_err());
    }

    #[test]
    fn counts_only_guest_frames_after_t() {
        let mut s = seen(&[10, 20, 30], &[]);
        s.extend(
            attribute(
                &[("primary-repl".into(), frames(&[(40, NODE_MAC, CLIENT_IP)]))],
                node_of,
            )
            .unwrap(),
        );
        assert_eq!(emitted_after(&s, GUEST_MAC, "primary", 20), 2);
        assert_eq!(emitted_after(&s, GUEST_MAC, "primary", 31), 0);
        assert_eq!(emitted_after(&s, GUEST_MAC, "standby", 0), 0);
    }

    #[test]
    fn guest_frames_list_the_nodes_links_and_classify_replies() {
        let mut s = seen(&[10], &[25]);
        s.extend(
            attribute(
                &[
                    ("standby-up".into(), vec![raw(20, ETHERTYPE_RARP)]),
                    ("primary-repl".into(), frames(&[(5, NODE_MAC, CLIENT_IP)])),
                ],
                node_of,
            )
            .unwrap(),
        );
        s.sort_by_key(|x| x.t);
        let links: Vec<String> = ["client-up", "primary-up", "standby-up", "witness-wit"]
            .map(String::from)
            .to_vec();
        let g = guest_frames(&s, GUEST_MAC, CLIENT_IP, 99, &links, &[PRIMARY, STANDBY]).unwrap();
        assert_eq!(
            g.render(),
            "bennu-guest-frames 1\nclock realtime\nuntil 99\n\
             captured primary-up primary\ncaptured standby-up standby\n\
             10 primary-up reply\n20 standby-up other\n25 standby-up reply\n"
        );
        // A guest frame on a link of a node the manifest does not list.
        assert!(guest_frames(&s, GUEST_MAC, CLIENT_IP, 99, &links, &[PRIMARY]).is_err());
        assert_eq!(first_rarp(&s, GUEST_MAC, STANDBY, 0), Some(20));
        assert_eq!(first_rarp(&s, GUEST_MAC, STANDBY, 21), None);
        assert_eq!(first_rarp(&s, GUEST_MAC, PRIMARY, 0), None);
    }

    fn raw(t: u64, ethertype: u16) -> Frame {
        let mut data = vec![0xff; 6];
        data.extend(GUEST_MAC);
        data.extend(ethertype.to_be_bytes());
        data.extend([0; 46]);
        Frame { t, data }
    }

    #[test]
    fn takeover_counts_what_preceded_the_first_reply() {
        let mut standby = vec![raw(20, ETHERTYPE_RARP), raw(21, ETHERTYPE_ARP)];
        standby.extend(frames(&[
            (25, GUEST_MAC, CLIENT_IP),
            (30, GUEST_MAC, CLIENT_IP),
        ]));
        standby.push(raw(31, ETHERTYPE_RARP));
        let primary = frames(&[(5, GUEST_MAC, CLIENT_IP), (15, GUEST_MAC, CLIENT_IP)]);
        let s = attribute(
            &[
                ("primary-up".into(), primary),
                ("standby-up".into(), standby),
            ],
            node_of,
        )
        .unwrap();
        let tk = takeover(&s, GUEST_MAC, CLIENT_IP, "standby", 10);
        assert_eq!(
            tk,
            Takeover {
                rarp_before_reply: 1,
                rarp: 2,
                arp_before_reply: 1,
                other_before_reply: 0,
                first_frame_t: Some(20),
                first_reply_t: Some(25),
                replies: 2,
                // The primary's reply at 15 precedes the standby's first
                // frame: the live phase of a migration, not a second emitter.
                replies_from_others: 0,
            }
        );
        // A primary reply after the standby started counts against it.
        let mut late = s.clone();
        late.extend(
            attribute(
                &[("primary-up".into(), frames(&[(26, GUEST_MAC, CLIENT_IP)]))],
                node_of,
            )
            .unwrap(),
        );
        late.sort_by_key(|x| x.t);
        assert_eq!(
            takeover(&late, GUEST_MAC, CLIENT_IP, "standby", 10).replies_from_others,
            1
        );
        assert_eq!(last_reply(&s, GUEST_MAC, CLIENT_IP, "primary"), Some(15));
        assert_eq!(last_reply(&s, GUEST_MAC, CLIENT_IP, "standby"), Some(30));
        assert_eq!(last_reply(&s, GUEST_MAC, CLIENT_IP, "witness"), None);
        // A node that never emitted: nothing at all.
        assert_eq!(
            takeover(&s, GUEST_MAC, CLIENT_IP, "witness", 0),
            Takeover::default()
        );
    }

    #[test]
    fn single_handover_is_not_two_emitters() {
        assert_eq!(two_emitters(&seen(&[1, 2, 3], &[4, 5]), GUEST_MAC), None);
        assert_eq!(two_emitters(&seen(&[], &[4, 5]), GUEST_MAC), None);
        assert_eq!(two_emitters(&[], GUEST_MAC), None);
    }

    #[test]
    fn interleaved_emitters_are_flagged() {
        let e = two_emitters(&seen(&[1, 2, 7], &[4, 5]), GUEST_MAC).unwrap();
        assert_eq!(
            e,
            TwoEmitters {
                a: "primary".into(),
                b: "standby".into(),
                a_t1: 2,
                b_t: 4,
                a_t2: 7
            }
        );
        // Frames of other MACs never count.
        let mut s = seen(&[1], &[4]);
        s.extend(
            attribute(
                &[("primary-up".into(), frames(&[(9, NODE_MAC, CLIENT_IP)]))],
                node_of,
            )
            .unwrap(),
        );
        assert_eq!(two_emitters(&s, GUEST_MAC), None);
    }

    #[test]
    fn summary_names_nodes_and_flag() {
        let out = render_summary(&seen(&[1, 7], &[4]), GUEST_MAC);
        assert!(out.contains("primary primary-up 2 2 1\n"), "{out}");
        assert!(out.contains("standby standby-up 1 1 4\n"), "{out}");
        assert!(
            out.contains("two-emitters primary standby 1 4 7\n"),
            "{out}"
        );
    }
}
