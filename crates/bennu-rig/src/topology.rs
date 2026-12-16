//! The rig's topology as plain data (PRD "Two rigs"). Pure: the IO layer
//! (`rig.rs`) builds exactly what is described here.
//!
//! ```text
//!               switch namespace
//!   br-up:   client-up  primary-up  standby-up         (client traffic)
//!   br-repl: primary-repl  standby-repl                (replication)
//!   br-wit:  primary-wit  standby-wit  witness-wit     (witness)
//! ```
//!
//! Every link is one veth pair: `<node>-<segment>` on the switch side (a
//! port of `br-<segment>`), `<segment>` inside the node's namespace. On the
//! primary and standby the `up` end is a port of the node bridge `br0`,
//! where the guest (later: QEMU's tap) is attached, so the guest keeps one
//! IP and MAC on either node.
//!
//! Cuts happen on the switch-side port, and the per-link capture sits on
//! that same port in front of the cut (see `rig.rs`), so it records what a
//! node tried to send even while its links are cut.

use std::net::Ipv4Addr;

pub const SWITCH: &str = "switch";
pub const CLIENT: &str = "client";
pub const PRIMARY: &str = "primary";
pub const STANDBY: &str = "standby";
pub const WITNESS: &str = "witness";

/// Every namespace of the rig except the per-node guest namespaces.
pub const NAMESPACES: [&str; 5] = [SWITCH, CLIENT, PRIMARY, STANDBY, WITNESS];

/// Nodes that host a guest behind their bridge.
pub const GUEST_NODES: [&str; 2] = [PRIMARY, STANDBY];

/// Name of the node bridge in primary and standby.
pub const NODE_BRIDGE: &str = "br0";
/// Guest-side interface name in a guest namespace, and the node-side port.
pub const GUEST_IF: &str = "eth0";
pub const GUEST_PORT: &str = "guest";
/// UDP port of the standby's detector on its replication address: the
/// heartbeats, which a shaped link carries in their own band.
pub const HEARTBEAT_PORT: u16 = 4446;

/// The guest's identity, the same on whichever node runs it.
pub const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x00, 0x00, 0x64];
pub const GUEST_IP: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 100);
/// A second, distinct guest; used where both nodes need one at once.
pub const OTHER_GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x00, 0x00, 0x65];
pub const OTHER_GUEST_IP: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 101);
pub const CLIENT_IP: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
/// TCP port of the guest transaction server.
pub const GUEST_PORT_TCP: u16 = 7000;
/// UDP port on the client that guest chatter is sent to.
pub const CHATTER_PORT: u16 = 7001;
pub const PREFIX_LEN: u8 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Segment {
    Up,
    Repl,
    Wit,
}

impl Segment {
    pub const ALL: [Segment; 3] = [Segment::Up, Segment::Repl, Segment::Wit];

    /// Interface name of the link inside the node's namespace.
    pub fn name(self) -> &'static str {
        match self {
            Segment::Up => "up",
            Segment::Repl => "repl",
            Segment::Wit => "wit",
        }
    }

    pub fn bridge(self) -> String {
        format!("br-{}", self.name())
    }

    /// Link MTU. The replication segment carries whole-machine
    /// checkpoints (about 22 MB per cut, back to back): jumbo frames, as
    /// on a dedicated replication link, cut the frame rate the per-link
    /// capture must keep up with about sixfold. The guest segment keeps
    /// the guest NIC's 1500.
    pub fn mtu(self) -> u32 {
        match self {
            Segment::Repl => 9000,
            Segment::Up | Segment::Wit => 1500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// `<node>-<segment>`; also the switch-side interface name (<= 15 bytes).
    pub name: String,
    pub node: &'static str,
    pub segment: Segment,
    /// Node-side address; `None` for an uplink bridged into the node's
    /// `br0` (the guest owns the address, not the node).
    pub addr: Option<Ipv4Addr>,
}

impl Link {
    fn new(node: &'static str, segment: Segment, addr: Option<Ipv4Addr>) -> Self {
        Link {
            name: format!("{node}-{}", segment.name()),
            node,
            segment,
            addr,
        }
    }
}

/// Every link of the rig.
pub fn links() -> Vec<Link> {
    use Segment::*;
    let ip = Ipv4Addr::new;
    vec![
        Link::new(CLIENT, Up, Some(CLIENT_IP)),
        Link::new(PRIMARY, Up, None),
        Link::new(STANDBY, Up, None),
        Link::new(PRIMARY, Repl, Some(ip(10, 0, 1, 1))),
        Link::new(STANDBY, Repl, Some(ip(10, 0, 1, 2))),
        Link::new(PRIMARY, Wit, Some(ip(10, 0, 2, 1))),
        Link::new(STANDBY, Wit, Some(ip(10, 0, 2, 2))),
        Link::new(WITNESS, Wit, Some(ip(10, 0, 2, 3))),
    ]
}

pub fn link(name: &str) -> Option<Link> {
    links().into_iter().find(|l| l.name == name)
}

/// The links a node owns, by name: what the manifest lists for it and what
/// a kill must cut.
pub fn links_of(node: &str) -> Vec<String> {
    links()
        .into_iter()
        .filter(|l| l.node == node)
        .map(|l| l.name)
        .collect()
}

/// Links on `segment`, by name.
pub fn segment_links(segment: Segment) -> Vec<String> {
    links()
        .into_iter()
        .filter(|l| l.segment == segment)
        .map(|l| l.name)
        .collect()
}

/// Node that owns a link.
pub fn node_of(link_name: &str) -> Option<&'static str> {
    link(link_name).map(|l| l.node)
}

/// The node whose link, or WireGuard tunnel ([`crate::tunnel`]), has
/// address `ip`.
pub fn node_at(ip: Ipv4Addr) -> Option<&'static str> {
    links()
        .into_iter()
        .find(|l| l.addr == Some(ip))
        .map(|l| l.node)
        .or_else(|| crate::tunnel::node_at(ip))
}

/// Address of `node` on `segment`.
pub fn addr(node: &str, segment: Segment) -> Option<Ipv4Addr> {
    links()
        .into_iter()
        .find(|l| l.node == node && l.segment == segment)
        .and_then(|l| l.addr)
}

pub fn fmt_mac(m: [u8; 6]) -> String {
    m.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// How a traffic check reaches its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// ICMP echo from the `from` namespace (node kernels answer).
    Ping,
    /// TCP connect + ID query to the guest server (the guest answers).
    Guest,
}

/// One traffic check of the link-cut matrix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub from: &'static str,
    pub to: Ipv4Addr,
    pub probe: Probe,
    /// Links the traffic crosses; it works iff none of them is cut.
    pub via: Vec<String>,
}

impl Path {
    pub fn label(&self) -> String {
        format!("{} -> {} ({})", self.from, self.to, self.via.join("+"))
    }
}

/// Host part of the switch's own address on each segment bridge. The
/// switch answers pings over exactly one link, which tells the two links of
/// a two-member segment (replication) apart.
pub const SWITCH_HOST: u8 = 254;

/// The switch's address on `segment`'s bridge.
pub fn switch_addr(segment: Segment) -> Ipv4Addr {
    let net = match segment {
        Segment::Up => 0,
        Segment::Repl => 1,
        Segment::Wit => 2,
    };
    Ipv4Addr::new(10, 0, net, SWITCH_HOST)
}

/// Paths of the link-cut matrix, with a guest on each node: the guest at
/// [`GUEST_IP`] on the primary, the one at [`OTHER_GUEST_IP`] on the standby.
/// End-to-end paths cross two links; the switch's pings cross one.
pub fn paths() -> Vec<Path> {
    use Segment::*;
    let via = |a: &str, b: &str| vec![a.to_string(), b.to_string()];
    let ping = |from, to_node, seg, a: &str, b: &str| Path {
        from,
        to: addr(to_node, seg).expect("topology: path target has an address"),
        probe: Probe::Ping,
        via: via(a, b),
    };
    let mut ps = vec![
        Path {
            from: CLIENT,
            to: GUEST_IP,
            probe: Probe::Guest,
            via: via("client-up", "primary-up"),
        },
        Path {
            from: CLIENT,
            to: OTHER_GUEST_IP,
            probe: Probe::Guest,
            via: via("client-up", "standby-up"),
        },
        ping(PRIMARY, STANDBY, Repl, "primary-repl", "standby-repl"),
        ping(PRIMARY, STANDBY, Wit, "primary-wit", "standby-wit"),
        ping(PRIMARY, WITNESS, Wit, "primary-wit", "witness-wit"),
        ping(STANDBY, WITNESS, Wit, "standby-wit", "witness-wit"),
    ];
    for l in links() {
        if let Some(to) = l.addr {
            ps.push(Path {
                from: SWITCH,
                to,
                probe: Probe::Ping,
                via: vec![l.name],
            });
        }
    }
    ps
}

/// Expected reachability of each path with `cut` links cut.
pub fn expected(paths: &[Path], cut: &str) -> Vec<bool> {
    paths
        .iter()
        .map(|p| !p.via.iter().any(|l| l == cut))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn link_names_fit_ifnamsiz_and_are_unique() {
        let ls = links();
        let names: BTreeSet<_> = ls.iter().map(|l| l.name.clone()).collect();
        assert_eq!(names.len(), ls.len());
        for l in &ls {
            assert!(l.name.len() <= 15, "{} exceeds IFNAMSIZ", l.name);
            // Valid as a manifest name: [a-z0-9][a-z0-9-]*.
            assert!(bennu_harness::text::parse_name(&l.name).is_ok());
        }
    }

    #[test]
    fn only_guest_node_uplinks_are_bridged() {
        for l in links() {
            let bridged = l.segment == Segment::Up && GUEST_NODES.contains(&l.node);
            assert_eq!(l.addr.is_none(), bridged, "{}", l.name);
        }
    }

    #[test]
    fn every_link_is_on_some_path_and_every_cut_is_distinguishable() {
        let ps = paths();
        for l in links() {
            let e = expected(&ps, &l.name);
            assert!(e.contains(&false), "cutting {} breaks no path", l.name);
            assert!(e.contains(&true), "cutting {} breaks every path", l.name);
        }
        // Distinct cuts break distinct path sets, so a cut of the wrong
        // link cannot pass for the right one.
        let sets: BTreeSet<Vec<bool>> = links().iter().map(|l| expected(&ps, &l.name)).collect();
        assert_eq!(sets.len(), links().len());
    }

    #[test]
    fn path_links_exist_and_connect_its_ends() {
        for p in paths() {
            for l in &p.via {
                assert!(link(l).is_some(), "{}: unknown link {l}", p.label());
            }
            if p.from != SWITCH {
                assert_eq!(node_of(&p.via[0]), Some(p.from), "{}", p.label());
            }
        }
    }

    #[test]
    fn primary_owns_three_links() {
        assert_eq!(
            links_of(PRIMARY),
            ["primary-up", "primary-repl", "primary-wit"]
        );
    }
}
