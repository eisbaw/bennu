//! A liveness probe answered by the primary's kernel (TASK-0113): one
//! ICMP echo over the replication link, sent by the standby's detector
//! when the heartbeat timeout passed, before it stops acks and claims.
//! No userspace thread on the primary has to win a CPU to answer, so an
//! isolated stall of the heartbeat sender (hyp H-28268fb8) becomes a
//! refused claim instead of a failover.
//!
//! What an answer proves is only that the path and a kernel behind the
//! primary's address are up, not that QEMU or the supervisor are: a hung
//! QEMU is caught by the QEMU age the heartbeats carry, and a hung
//! supervisor by [`crate::detect::SILENT_BOUND`]: the detector refuses
//! claims only while the primary was heard within it. On the single-host rig both
//! nodes share one kernel, so there an answer says only that the link is
//! not cut.

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::fd::FromRawFd;
use std::time::{Duration, Instant};

use crate::rig::Result;

const ECHO_REQUEST: u8 = 8;
const ECHO_REPLY: u8 = 0;

/// The RFC 1071 Internet checksum of `b`. Pure.
pub fn checksum(b: &[u8]) -> u16 {
    let mut sum: u32 = b
        .chunks(2)
        .map(|c| u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])))
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// An ICMP echo request (header only, no payload) with `id` and `seq`. Pure.
pub fn echo_request(id: u16, seq: u16) -> [u8; 8] {
    let mut m = [ECHO_REQUEST, 0, 0, 0, 0, 0, 0, 0];
    m[4..6].copy_from_slice(&id.to_be_bytes());
    m[6..8].copy_from_slice(&seq.to_be_bytes());
    let c = checksum(&m);
    m[2..4].copy_from_slice(&c.to_be_bytes());
    m
}

/// Whether `packet` (an IPv4 datagram as a raw socket reads it, header
/// included) is the echo reply from `from` to request `id`/`seq`. Pure.
pub fn is_reply(packet: &[u8], from: Ipv4Addr, id: u16, seq: u16) -> bool {
    let Some(&vihl) = packet.first() else {
        return false;
    };
    let ihl = usize::from(vihl & 0x0f) * 4;
    if vihl >> 4 != 4 || packet.len() < ihl + 8 || ihl < 20 {
        return false;
    }
    let src = Ipv4Addr::new(packet[12], packet[13], packet[14], packet[15]);
    let m = &packet[ihl..];
    src == from
        && m[0] == ECHO_REPLY
        && m[1] == 0
        && m[4..6] == id.to_be_bytes()
        && m[6..8] == seq.to_be_bytes()
}

/// A raw ICMP socket aimed at one address (needs `CAP_NET_RAW` in the
/// namespace; the rig's nodes run as root of their user namespace).
pub struct Probe {
    /// A raw IPv4/ICMP socket. Held as a `UdpSocket` only for its
    /// `send_to`, `recv` and read timeout, which are the plain socket
    /// calls; the port in `send_to` is ignored for a raw socket.
    sock: UdpSocket,
    to: Ipv4Addr,
    id: u16,
}

unsafe extern "C" {
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
}

const AF_INET: i32 = 2;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0o2000000;
const IPPROTO_ICMP: i32 = 1;

impl Probe {
    pub fn open(to: Ipv4Addr) -> Result<Probe> {
        // SAFETY: plain socket(2); the result is checked and owned below.
        let fd = unsafe { socket(AF_INET, SOCK_RAW | SOCK_CLOEXEC, IPPROTO_ICMP) };
        if fd < 0 {
            return Err(format!(
                "probe: raw ICMP socket: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(Probe {
            // SAFETY: a fresh fd nothing else owns.
            sock: unsafe { UdpSocket::from_raw_fd(fd) },
            to,
            id: (std::process::id() & 0xffff) as u16,
        })
    }

    /// Send echo request `seq`; the round trip if its reply came within
    /// `deadline`, `None` if not ([`Probe::send`] then [`Probe::reply`]).
    pub fn echo(&self, seq: u16, deadline: Duration) -> Result<Option<Duration>> {
        let sent = self.send(seq)?;
        self.reply(seq, sent, deadline)
    }

    /// Send echo request `seq`; when it left.
    pub fn send(&self, seq: u16) -> Result<Instant> {
        let start = Instant::now();
        self.sock
            .send_to(&echo_request(self.id, seq), SocketAddrV4::new(self.to, 0))
            .map_err(|e| format!("probe {}: send: {e}", self.to))?;
        Ok(start)
    }

    /// The round trip of request `seq`, sent at `start`, if its reply came
    /// by `start + deadline` (waiting until then at most), `None` if not.
    /// Past the deadline the replies already queued still count: then the
    /// kernel answered and this thread was the late one (the round trip
    /// returned is then over the deadline). Replies to earlier requests
    /// are skipped: give each request a new `seq`.
    pub fn reply(&self, seq: u16, start: Instant, deadline: Duration) -> Result<Option<Duration>> {
        let err = |what: &str, e: io::Error| format!("probe {}: {what}: {e}", self.to);
        // A call past its deadline leaves the socket non-blocking.
        self.sock
            .set_nonblocking(false)
            .map_err(|e| err("socket", e))?;
        let mut buf = [0u8; 1500];
        loop {
            let left = deadline.saturating_sub(start.elapsed());
            if left.is_zero() {
                self.sock.set_nonblocking(true)
            } else {
                self.sock.set_read_timeout(Some(left))
            }
            .map_err(|e| err("socket", e))?;
            match self.sock.recv(&mut buf) {
                Ok(n) if is_reply(&buf[..n], self.to, self.id, seq) => {
                    return Ok(Some(start.elapsed()));
                }
                // Other ICMP in this namespace (copies of our own requests,
                // other pings, late replies to earlier probes).
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if left.is_zero() {
                        return Ok(None);
                    }
                }
                Err(e) => return Err(err("recv", e)),
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_of_the_rfc1071_example() {
        // RFC 1071 section 3: the one's complement sum is 0xddf2.
        let b = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(checksum(&b), !0xddf2);
        // A message carrying its own checksum sums to zero.
        assert_eq!(checksum(&echo_request(0x1234, 7)), 0);
    }

    /// An IPv4 packet from `src` carrying `icmp`.
    fn ip(src: [u8; 4], icmp: &[u8]) -> Vec<u8> {
        let mut p = vec![0x45, 0, 0, 0, 0, 0, 0, 0, 64, 1, 0, 0];
        p.extend(src);
        p.extend([10, 0, 1, 2]);
        p.extend(icmp);
        p
    }

    #[test]
    fn only_the_matching_reply_from_the_target_counts() {
        let to = Ipv4Addr::new(10, 0, 1, 1);
        let mut reply = echo_request(5, 9);
        reply[0] = ECHO_REPLY;
        assert!(is_reply(&ip([10, 0, 1, 1], &reply), to, 5, 9));
        // Another sequence, id or sender; our own request; a cut-short packet.
        assert!(!is_reply(&ip([10, 0, 1, 1], &reply), to, 5, 8));
        assert!(!is_reply(&ip([10, 0, 1, 1], &reply), to, 6, 9));
        assert!(!is_reply(&ip([10, 0, 1, 3], &reply), to, 5, 9));
        assert!(!is_reply(&ip([10, 0, 1, 1], &echo_request(5, 9)), to, 5, 9));
        assert!(!is_reply(&ip([10, 0, 1, 1], &reply[..4]), to, 5, 9));
        assert!(!is_reply(&[], to, 5, 9));
    }
}
