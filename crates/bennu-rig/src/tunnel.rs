//! TASK-0141: the rig's control and replication traffic through a
//! WireGuard tunnel between the two data nodes and the witness (`-wg`
//! eval cells, the `node-tunnel` journey, the `forge-*` checks). Each of
//! the three gets `wg0` with a key pair made for the run (`wg genkey`,
//! never stored), a tunnel address on [`NET`], and the other two as
//! peers: the data nodes reach each other over the replication segment
//! and the witness over the witness segment, so a link cut at the switch
//! still cuts the same path. While the tunnel is up, the rig's
//! replication addresses ([`crate::poc`]'s receiver, heartbeat and probe
//! targets, the node configs) and the witness's address
//! ([`crate::fence::witness_addr`]) are the tunnel's. The fence agent
//! (the switch's stand-in for a BMC or switch-port fence) stays clear.
//!
//! The source filter: a listener bound to a tunnel address still gets a
//! packet for that address that arrives on a clear interface (Linux's
//! weak host model), whatever its source. So each node drops every packet
//! for a tunnel address that did not come out of `wg0` (or loopback)
//! ([`filter_script`]). Strict `rp_filter` alone would not do: it stops a
//! spoofed source, but a claim names its node in the line, so an attacker
//! on the witness segment needs no spoofed source to send one.
//!
//! One scenario per rig process, so "the tunnel is up" is one process-wide
//! flag, set once by [`up`] and never cleared.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::rig::{Result, Rig};
use crate::topology::{self as topo, PRIMARY, STANDBY, WITNESS};

/// The tunnel's /24; node k of [`MESH`] is `.k+1`.
pub const NET: [u8; 3] = [10, 0, 4];
/// The nodes on the tunnel, each a peer of the other two.
pub const MESH: [&str; 3] = [PRIMARY, STANDBY, WITNESS];
/// The tunnel's MTU: the replication segment's (9000) less WireGuard's 80
/// bytes of IPv6 outer header, UDP and WireGuard framing. Above the
/// witness segment's 1500: its few small datagrams never fill that.
pub const MTU: u32 = 8920;
/// WireGuard's UDP port on each node's clear address.
pub const PORT: u16 = 51820;
/// The nft table of the source filter.
const TABLE: &str = "bennu-tunnel";

static UP: AtomicBool = AtomicBool::new(false);

/// Whether this process brought the tunnel up.
pub fn enabled() -> bool {
    UP.load(Ordering::SeqCst)
}

/// `node`'s tunnel address. Pure.
pub fn addr(node: &str) -> Ipv4Addr {
    let k = MESH
        .iter()
        .position(|n| *n == node)
        .expect("a mesh node has a tunnel address");
    Ipv4Addr::new(NET[0], NET[1], NET[2], k as u8 + 1)
}

/// The mesh node at tunnel address `ip`, if any. Pure.
pub fn node_at(ip: Ipv4Addr) -> Option<&'static str> {
    MESH.into_iter().find(|n| addr(n) == ip)
}

/// The clear address `node` reaches `peer`'s WireGuard on: the
/// replication segment between the data nodes, else the witness segment.
/// Pure.
pub fn endpoint(node: &str, peer: &str) -> Ipv4Addr {
    let data = |n: &str| topo::GUEST_NODES.contains(&n);
    let seg = if data(node) && data(peer) {
        topo::Segment::Repl
    } else {
        topo::Segment::Wit
    };
    topo::addr(peer, seg).expect("a mesh node has a clear address on the segment it shares")
}

/// `wg set` for `node` with `peers` (name, public key), its private key
/// read from stdin. Pure.
pub fn set_argv(node: &str, peers: &[(&str, &str)]) -> Vec<String> {
    let mut a: Vec<String> = [
        "wg",
        "set",
        "wg0",
        "listen-port",
        &PORT.to_string(),
        "private-key",
        "/dev/stdin",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (peer, key) in peers {
        a.extend([
            "peer".into(),
            key.to_string(),
            "allowed-ips".into(),
            format!("{}/32", addr(peer)),
            "endpoint".into(),
            format!("{}:{PORT}", endpoint(node, peer)),
        ]);
    }
    a
}

/// The source filter as an `nft -f` script: drop, and count, every packet
/// for a tunnel address that did not arrive on `wg0` or loopback. Pure.
pub fn filter_script() -> String {
    format!(
        "table inet {TABLE} {{\n\
         \tchain input {{\n\
         \t\ttype filter hook input priority 0; policy accept;\n\
         \t\tip daddr {}.{}.{}.0/24 iifname != {{ \"wg0\", \"lo\" }} counter drop\n\
         \t}}\n\
         }}\n",
        NET[0], NET[1], NET[2]
    )
}

/// The packets the filter dropped, from `nft list table` output. Pure.
pub fn parse_dropped(listing: &str) -> Result<u64> {
    listing
        .split_once("counter packets ")
        .and_then(|(_, r)| r.split(' ').next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("no drop counter in:\n{listing}"))
}

/// Bring the tunnel up on every node of [`MESH`], each with the source
/// filter, and switch the rig's addresses to it; logged as a rig note.
pub fn up(rig: &mut Rig) -> Result<()> {
    let mut keys = Vec::new();
    for node in MESH {
        let private = rig.run(node, &["wg", "genkey"])?;
        let public = rig.run_stdin(node, &["wg", "pubkey"], &private)?;
        keys.push((node, private, public.trim().to_string()));
    }
    for (node, private, _) in &keys {
        let peers: Vec<(&str, &str)> = keys
            .iter()
            .filter(|(n, ..)| n != node)
            .map(|(n, _, public)| (*n, public.as_str()))
            .collect();
        let a = format!("{}/24", addr(node));
        rig.run(node, &["ip", "link", "add", "wg0", "type", "wireguard"])?;
        let set = set_argv(node, &peers);
        rig.run_stdin(
            node,
            &set.iter().map(String::as_str).collect::<Vec<_>>(),
            private,
        )?;
        rig.run(node, &["ip", "addr", "add", &a, "dev", "wg0"])?;
        rig.run(
            node,
            &["ip", "link", "set", "wg0", "mtu", &MTU.to_string(), "up"],
        )?;
        rig.run_stdin(node, &["nft", "-f", "-"], &filter_script())?;
    }
    UP.store(true, Ordering::SeqCst);
    let mesh: Vec<String> = MESH.iter().map(|n| format!("{n} {}", addr(n))).collect();
    rig.event(|t| bennu_harness::rig_log::RigEvent::Note {
        t,
        text: format!(
            "tunnel: wg0 mesh {}, mtu {MTU}, source filter on",
            mesh.join(", ")
        ),
    })
    .map(drop)
}

/// Remove `node`'s source filter: the `forge-*` checks' red half.
pub fn unfilter(rig: &mut Rig, node: &str) -> Result<()> {
    rig.run(node, &["nft", "delete", "table", "inet", TABLE])
        .map(drop)
}

/// The packets `node`'s source filter dropped so far.
pub fn dropped(rig: &mut Rig, node: &str) -> Result<u64> {
    parse_dropped(&rig.run(node, &["nft", "list", "table", "inet", TABLE])?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_peer_settings() {
        assert_eq!(addr(PRIMARY), Ipv4Addr::new(10, 0, 4, 1));
        assert_eq!(addr(STANDBY), Ipv4Addr::new(10, 0, 4, 2));
        assert_eq!(addr(WITNESS), Ipv4Addr::new(10, 0, 4, 3));
        assert_eq!(node_at(Ipv4Addr::new(10, 0, 4, 3)), Some(WITNESS));
        assert_eq!(node_at(Ipv4Addr::new(10, 0, 4, 9)), None);
        let a = set_argv(PRIMARY, &[(STANDBY, "SKEY"), (WITNESS, "WKEY")]).join(" ");
        assert!(
            a.contains("peer SKEY allowed-ips 10.0.4.2/32 endpoint 10.0.1.2:51820"),
            "{a}"
        );
        assert!(
            a.contains("peer WKEY allowed-ips 10.0.4.3/32 endpoint 10.0.2.3:51820"),
            "{a}"
        );
        let w = set_argv(WITNESS, &[(PRIMARY, "PKEY")]).join(" ");
        assert!(
            w.contains("peer PKEY allowed-ips 10.0.4.1/32 endpoint 10.0.2.1:51820"),
            "{w}"
        );
    }

    #[test]
    fn filter_drops_tunnel_addresses_off_the_tunnel() {
        let s = filter_script();
        assert!(
            s.contains("ip daddr 10.0.4.0/24 iifname != { \"wg0\", \"lo\" } counter drop"),
            "{s}"
        );
        let listing = "table inet bennu-tunnel {\n\tchain input {\n\t\ttype filter hook input priority filter; policy accept;\n\t\tip daddr 10.0.4.0/24 iifname != { \"lo\", \"wg0\" } counter packets 7 bytes 420 drop\n\t}\n}\n";
        assert_eq!(parse_dropped(listing), Ok(7));
        assert!(parse_dropped("table inet bennu-tunnel {}").is_err());
    }
}
