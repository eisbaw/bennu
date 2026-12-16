//! TASK-0141: the replication path through a WireGuard tunnel between the
//! two data nodes (`-wg` eval cells). Each node gets `wg0` with a key pair
//! made for the run (`wg genkey`, never stored), the peer's endpoint on
//! its replication address, and a tunnel address on [`NET`]. While the
//! tunnel is up, the rig's replication addresses ([`crate::poc`]'s
//! receiver, heartbeat and probe targets) are the tunnel's: the batch
//! stream, its acks, the heartbeats and the detector's probe all ride it.
//! The witness and fence traffic stay on their own segment.
//!
//! One scenario per rig process, so "the tunnel is up" is one process-wide
//! flag, set once by [`up`] and never cleared.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::rig::{Result, Rig};
use crate::topology::{self as topo, PRIMARY, STANDBY};

/// The tunnel's /24; node k of [`topo::GUEST_NODES`] is `.k+1`.
pub const NET: [u8; 3] = [10, 0, 4];
/// The replication segment's MTU (9000) less WireGuard's 80 bytes of IPv6
/// outer header, UDP and WireGuard framing.
pub const MTU: u32 = 8920;
/// WireGuard's UDP port on each node's replication address.
pub const PORT: u16 = 51820;

static UP: AtomicBool = AtomicBool::new(false);

/// Whether this process brought the tunnel up.
pub fn enabled() -> bool {
    UP.load(Ordering::SeqCst)
}

/// `node`'s tunnel address. Pure.
pub fn addr(node: &str) -> Ipv4Addr {
    let k = topo::GUEST_NODES
        .iter()
        .position(|n| *n == node)
        .expect("a data node has a tunnel address");
    Ipv4Addr::new(NET[0], NET[1], NET[2], k as u8 + 1)
}

/// `wg set` for `node`, its private key read from stdin. Pure.
pub fn set_argv(peer_pub: &str, peer: &str) -> Vec<String> {
    let endpoint = topo::addr(peer, topo::Segment::Repl).expect("a data node has a replication address");
    [
        "wg", "set", "wg0", "listen-port", &PORT.to_string(), "private-key", "/dev/stdin",
        "peer", peer_pub, "allowed-ips", &format!("{}/32", addr(peer)),
        "endpoint", &format!("{endpoint}:{PORT}"),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Bring the tunnel up on both data nodes and switch the rig's replication
/// addresses to it; logged as a rig note.
pub fn up(rig: &mut Rig) -> Result<()> {
    let mut keys = Vec::new();
    for node in [PRIMARY, STANDBY] {
        let private = rig.run(node, &["wg", "genkey"])?;
        let public = rig.run_stdin(node, &["wg", "pubkey"], &private)?;
        keys.push((node, private, public.trim().to_string()));
    }
    for (i, (node, private, _)) in keys.iter().enumerate() {
        let (peer, _, peer_pub) = &keys[1 - i];
        let a = format!("{}/24", addr(node));
        rig.run(node, &["ip", "link", "add", "wg0", "type", "wireguard"])?;
        let set = set_argv(peer_pub, peer);
        rig.run_stdin(node, &set.iter().map(String::as_str).collect::<Vec<_>>(), private)?;
        rig.run(node, &["ip", "addr", "add", &a, "dev", "wg0"])?;
        rig.run(node, &["ip", "link", "set", "wg0", "mtu", &MTU.to_string(), "up"])?;
    }
    UP.store(true, Ordering::SeqCst);
    rig.event(|t| bennu_harness::rig_log::RigEvent::Note {
        t,
        text: format!(
            "tunnel: wg0 {} {} <-> {} {}, mtu {MTU}",
            PRIMARY,
            addr(PRIMARY),
            STANDBY,
            addr(STANDBY)
        ),
    })
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_peer_settings() {
        assert_eq!(addr(PRIMARY), Ipv4Addr::new(10, 0, 4, 1));
        assert_eq!(addr(STANDBY), Ipv4Addr::new(10, 0, 4, 2));
        let a = set_argv("PEERKEY", STANDBY).join(" ");
        assert!(a.contains("peer PEERKEY allowed-ips 10.0.4.2/32 endpoint 10.0.1.2:51820"), "{a}");
    }
}
