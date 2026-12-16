//! PoC-J: a packet journal on the standby, so a failover does
//! not wait for the client's TCP retransmit (200 ms floor).
//!
//! - Ingress: the switch mirrors what the client sends (`tc mirred` on the
//!   client's port, [`crate::rig::Rig::start_journal_mirror`]) to the
//!   standby's journal link [`LINK`]. A thread keeps the frames for the
//!   guest's MAC in a [`Ring`], stamped on arrival. After promotion the
//!   frames that arrived after the parent of the promoted epoch was acked
//!   are injected into the guest (written to its tap): the cut of epoch E
//!   follows the primary's read of the ack of E's parent (one batch in
//!   flight), so every frame the promoted guest has not seen is among them.
//!   Older ones come along too; a TCP segment the guest already has is a
//!   duplicate it drops.
//! - Egress: each batch carries the guest frames the gate held for its
//!   epoch (`x-bennu-cut` `frames`, `delta.rs`). After promotion the
//!   frames of the promoted epoch are re-emitted on the uplink: the old
//!   primary may have died between the ack and its release. If it did
//!   release them, the client drops the duplicates.
//!
//! Both happen only after the witness's grant and the promotion
//! (`receiver.rs`): a standby that emits while the primary still holds
//! authority is a second emitter (PRD invariant 4).
//!
//! Pure: [`Ring`], [`for_mac`], [`fix_checksums`], [`Commits`]. IO: an
//! `AF_PACKET` socket per interface ([`RawLink`]) and the ring's thread.

use std::collections::VecDeque;
use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex};

use bennu_harness::text::now_ns;

use crate::rig::Result;

/// The journal link inside the standby's namespace (switch side:
/// `standby-jrn`). Not bridged: nothing on it reaches the guest by itself.
pub const LINK: &str = "jrn";
/// Its switch-side end.
pub const SWITCH_END: &str = "standby-jrn";
/// How long the ring keeps a frame. A failover needs the frames since the
/// parent of the last committed epoch was acked: one cut cycle (tens of
/// ms) plus detection (50 ms); a second leaves room on a loaded host.
pub const KEEP_NS: u64 = 1_000_000_000;
/// Bounds the ring if the client floods.
pub const KEEP_FRAMES: usize = 4096;

/// Frames stamped on arrival, oldest first, bounded by age and count.
#[derive(Debug, Default)]
pub struct Ring {
    frames: VecDeque<(u64, Vec<u8>)>,
    /// Frames dropped for the count bound (age drops are expected).
    pub overflowed: u64,
}

impl Ring {
    /// Keep `frame` stamped `t`; drop what is older than [`KEEP_NS`]
    /// before `t`, and the oldest beyond [`KEEP_FRAMES`].
    pub fn push(&mut self, t: u64, frame: Vec<u8>) {
        while self
            .frames
            .front()
            .is_some_and(|(f, _)| f.saturating_add(KEEP_NS) < t)
        {
            self.frames.pop_front();
        }
        if self.frames.len() == KEEP_FRAMES {
            self.frames.pop_front();
            self.overflowed += 1;
        }
        self.frames.push_back((t, frame));
    }

    /// The frames stamped at or after `t`, in arrival order.
    pub fn since(&self, t: u64) -> Vec<Vec<u8>> {
        self.frames
            .iter()
            .filter(|(f, _)| *f >= t)
            .map(|(_, d)| d.clone())
            .collect()
    }
}

/// Whether `frame` is addressed to `mac` (unicast to the guest). Pure.
pub fn for_mac(frame: &[u8], mac: [u8; 6]) -> bool {
    frame.len() >= 14 && frame[..6] == mac
}

/// Recompute the IPv4 header checksum and the TCP or UDP checksum of an
/// Ethernet frame in place. A frame mirrored off a veth may carry a
/// checksum the sender left to offload (`CHECKSUM_PARTIAL`): written to
/// the tap as is, the guest would drop it. Anything else (not IPv4, a
/// fragment, a truncated header) is left as it is. Pure.
pub fn fix_checksums(frame: &mut [u8]) {
    if frame.len() < 14 + 20 || frame[12..14] != [0x08, 0x00] {
        return;
    }
    let ip = &mut frame[14..];
    let ihl = usize::from(ip[0] & 0x0f) * 4;
    let total = usize::from(u16::from_be_bytes([ip[2], ip[3]]));
    if ip[0] >> 4 != 4 || ihl < 20 || total < ihl || total > ip.len() {
        return;
    }
    ip[10..12].fill(0);
    let c = fold(sum(&ip[..ihl], 0));
    ip[10..12].copy_from_slice(&c.to_be_bytes());
    let fragment = u16::from_be_bytes([ip[6], ip[7]]) & 0x3fff != 0;
    let proto = ip[9];
    let at = match proto {
        6 => 16,
        17 => 6,
        _ => return,
    };
    if fragment || total - ihl < at + 2 {
        return;
    }
    let mut pseudo = [0u8; 12];
    pseudo[..8].copy_from_slice(&ip[12..20]);
    pseudo[9] = proto;
    pseudo[10..12].copy_from_slice(&u16::try_from(total - ihl).unwrap_or(0).to_be_bytes());
    let l4 = &mut ip[ihl..total];
    l4[at..at + 2].fill(0);
    let mut c = fold(sum(l4, sum(&pseudo, 0)));
    if proto == 17 && c == 0 {
        c = 0xffff;
    }
    l4[at..at + 2].copy_from_slice(&c.to_be_bytes());
}

fn sum(data: &[u8], mut acc: u32) -> u32 {
    let (pairs, rest) = data.as_chunks::<2>();
    for p in pairs {
        acc += u32::from(u16::from_be_bytes(*p));
    }
    if let [b] = rest {
        acc += u32::from(*b) << 8;
    }
    acc
}

fn fold(mut acc: u32) -> u16 {
    while acc > 0xffff {
        acc = (acc & 0xffff) + (acc >> 16);
    }
    !(acc as u16)
}

/// The standby's newest commits, `(epoch, stamp)` oldest first, the stamp
/// taken just before the epoch's ack left (its `committed` line). Kept in
/// memory so the replay bound at failover costs nothing that grows with
/// uptime; only the last `k + 1` matter with `k` batches in flight.
#[derive(Debug, Clone)]
pub struct Commits {
    keep: usize,
    recent: VecDeque<(u64, u64)>,
}

impl Commits {
    /// A record for up to `k` batches in flight (PoC-G; 0 counts as 1).
    pub fn new(k: u64) -> Commits {
        Commits {
            keep: usize::try_from(k.max(1))
                .unwrap_or(usize::MAX)
                .saturating_add(1),
            recent: VecDeque::new(),
        }
    }

    /// Record the commit of `epoch`, acked at `t`.
    pub fn push(&mut self, epoch: u64, t: u64) {
        if self.recent.len() == self.keep {
            self.recent.pop_front();
        }
        self.recent.push_back((epoch, t));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.recent.len()
    }

    /// The stamp from which journaled frames are injected after promoting
    /// an epoch with parent `parent`, with up to `k` batches in flight
    /// (PoC-G): the cut of that epoch followed the primary's read of the
    /// ack of its `k`-th ancestor, so the bound is that ancestor's commit
    /// stamp (commits are in parent order, so the ancestor is `k - 1`
    /// commits before `parent`'s). `0` (everything kept) when the chain
    /// starts at the seed, or if the commit is not recorded.
    /// Over-replay costs only duplicates the guest's TCP drops. Pure.
    pub fn replay_bound(&self, parent: u64, k: u64) -> u64 {
        if parent == 0 {
            return 0;
        }
        let back = usize::try_from(k.max(1) - 1).unwrap_or(usize::MAX);
        self.recent
            .iter()
            .position(|&(e, _)| e == parent)
            .and_then(|i| i.checked_sub(back))
            .map_or(0, |i| self.recent[i].1)
    }
}

unsafe extern "C" {
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    fn bind(fd: i32, addr: *const SockaddrLl, len: u32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn if_nametoindex(name: *const std::ffi::c_char) -> u32;
}

const AF_PACKET: i32 = 17;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0o2000000;
const ETH_P_ALL: u16 = 0x0003;

#[repr(C)]
struct SockaddrLl {
    family: u16,
    protocol: u16,
    ifindex: i32,
    hatype: u16,
    pkttype: u8,
    halen: u8,
    addr: [u8; 8],
}

/// An `AF_PACKET` socket bound to one interface of this namespace: sends
/// whole Ethernet frames out of it, and (with `receive`) reads every frame
/// it gets.
pub struct RawLink {
    fd: OwnedFd,
    name: String,
}

impl RawLink {
    pub fn open(name: &str, receive: bool) -> Result<RawLink> {
        let c = CString::new(name).map_err(|e| format!("{name}: {e}"))?;
        // SAFETY: a NUL-terminated name; the result is checked.
        let ifindex = unsafe { if_nametoindex(c.as_ptr()) };
        if ifindex == 0 {
            return Err(format!("{name}: {}", io::Error::last_os_error()));
        }
        // Protocol 0 receives nothing: a send-only socket.
        let proto = if receive { ETH_P_ALL.to_be() } else { 0 };
        // SAFETY: plain socket(2); the result is checked and owned below.
        let fd = unsafe { socket(AF_PACKET, SOCK_RAW | SOCK_CLOEXEC, i32::from(proto)) };
        if fd < 0 {
            return Err(format!("packet socket: {}", io::Error::last_os_error()));
        }
        // SAFETY: a fresh fd nothing else owns.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let sa = SockaddrLl {
            family: AF_PACKET as u16,
            protocol: proto,
            ifindex: i32::try_from(ifindex).map_err(|e| e.to_string())?,
            hatype: 0,
            pkttype: 0,
            halen: 0,
            addr: [0; 8],
        };
        let len = u32::try_from(std::mem::size_of::<SockaddrLl>()).map_err(|e| e.to_string())?;
        // SAFETY: `sa` is a valid sockaddr_ll of `len` bytes.
        if unsafe { bind(fd.as_raw_fd(), &sa, len) } != 0 {
            return Err(format!("bind {name}: {}", io::Error::last_os_error()));
        }
        Ok(RawLink {
            fd,
            name: name.to_string(),
        })
    }

    pub fn send(&self, frame: &[u8]) -> Result<()> {
        // SAFETY: `frame` is valid for its length.
        let n = unsafe { send(self.fd.as_raw_fd(), frame.as_ptr(), frame.len(), 0) };
        if n != frame.len() as isize {
            return Err(format!(
                "send {} bytes on {}: {}",
                frame.len(),
                self.name,
                io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    pub(crate) fn recv(&self, buf: &mut [u8]) -> Result<usize> {
        // SAFETY: `buf` is valid and writable for its length.
        let n = unsafe { recv(self.fd.as_raw_fd(), buf.as_mut_ptr(), buf.len(), 0) };
        usize::try_from(n)
            .map_err(|_| format!("recv on {}: {}", self.name, io::Error::last_os_error()))
    }
}

/// Start the ingress journal: a thread reading [`LINK`] into the ring,
/// keeping the frames addressed to `mac`. It runs until the process ends;
/// a read error ends it with a message (later failovers then inject
/// nothing, and say so).
pub fn start(mac: [u8; 6]) -> Result<Arc<Mutex<Ring>>> {
    let link = RawLink::open(LINK, true)?;
    let ring = Arc::new(Mutex::new(Ring::default()));
    let r = Arc::clone(&ring);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 65536];
        loop {
            let n = match link.recv(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    eprintln!("bennu-rig receive: journal: {e}; journal stopped");
                    return;
                }
            };
            let t = now_ns();
            if !for_mac(&buf[..n], mac) {
                continue;
            }
            match r.lock() {
                Ok(mut g) => g.push(t, buf[..n].to_vec()),
                Err(_) => return,
            }
        }
    });
    Ok(ring)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: [u8; 6] = [0x52, 0x54, 0, 0, 0, 0x64];

    #[test]
    fn ring_keeps_by_age_and_count_and_selects_by_stamp() {
        let mut r = Ring::default();
        r.push(10, vec![1]);
        r.push(20, vec![2]);
        r.push(30, vec![3]);
        assert_eq!(r.since(20), [vec![2], vec![3]]);
        assert_eq!(r.since(0).len(), 3);
        // A frame more than KEEP_NS older than the newest is dropped.
        r.push(20 + KEEP_NS, vec![4]);
        assert_eq!(r.since(0), [vec![2], vec![3], vec![4]]);
        let mut full = Ring::default();
        for i in 0..KEEP_FRAMES as u64 + 2 {
            full.push(i, vec![]);
        }
        assert_eq!((full.since(0).len(), full.overflowed), (KEEP_FRAMES, 2));
    }

    #[test]
    fn only_frames_to_the_guest() {
        let mut f = vec![0u8; 60];
        f[..6].copy_from_slice(&MAC);
        assert!(for_mac(&f, MAC));
        f[0] = 0xff;
        assert!(!for_mac(&f, MAC));
        assert!(!for_mac(&MAC, MAC));
    }

    /// An IPv4 frame: Ethernet header, 20-byte IP header, `l4`.
    fn ipv4(proto: u8, l4: &[u8]) -> Vec<u8> {
        let mut f = MAC.to_vec();
        f.extend_from_slice(&[2, 0, 0, 0, 0, 1, 0x08, 0x00]);
        let total = u16::try_from(20 + l4.len()).unwrap().to_be_bytes();
        f.extend_from_slice(&[
            0x45, 0, total[0], total[1], 0, 0, 0x40, 0, 64, proto, 0xde, 0xad,
        ]);
        f.extend_from_slice(&[10, 0, 0, 1, 10, 0, 0, 100]);
        f.extend_from_slice(l4);
        f
    }

    /// RFC 1071 check, independent of the writer: the one's complement sum
    /// over the header (and over pseudo-header plus segment) is all ones.
    fn valid(f: &[u8]) -> bool {
        let ip = &f[14..];
        let ones = |d: &[u8]| {
            let mut s: u32 = d
                .chunks(2)
                .map(|c| u32::from(c[0]) << 8 | u32::from(*c.get(1).unwrap_or(&0)))
                .sum();
            while s > 0xffff {
                s = (s & 0xffff) + (s >> 16);
            }
            s == 0xffff
        };
        let mut pseudo = ip[12..20].to_vec();
        pseudo.extend_from_slice(&[0, ip[9]]);
        pseudo.extend_from_slice(&u16::try_from(ip.len() - 20).unwrap().to_be_bytes());
        pseudo.extend_from_slice(&ip[20..]);
        ones(&ip[..20]) && ones(&pseudo)
    }

    /// A frame left with offloaded (wrong) checksums comes out valid; a
    /// valid one is unchanged; a non-IPv4 frame is left alone.
    #[test]
    fn checksums_are_recomputed() {
        // TCP, 20-byte header with the PSH|ACK flags, an odd-length payload.
        let mut tcp = vec![
            0xb0, 0xe8, 0x1b, 0x58, 0, 0, 0, 1, 0, 0, 0, 2, 0x50, 0x18, 0x20, 0,
        ];
        tcp.extend_from_slice(&[0x12, 0x34, 0, 0, b'a', b'b', b'c']);
        let mut f = ipv4(6, &tcp);
        assert!(!valid(&f));
        fix_checksums(&mut f);
        assert!(valid(&f));
        let fixed = f.clone();
        fix_checksums(&mut f);
        assert_eq!(f, fixed);
        let mut u = ipv4(17, &[0x1b, 0x59, 0x1b, 0x59, 0, 10, 0x77, 0x77, 0xab, 0xcd]);
        fix_checksums(&mut u);
        assert!(valid(&u));
        let mut arp = ipv4(6, &tcp);
        arp[12..14].copy_from_slice(&[0x08, 0x06]);
        let before = arp.clone();
        fix_checksums(&mut arp);
        assert_eq!(arp, before);
    }

    fn commits(pairs: &[(u64, u64)], k: u64) -> Commits {
        let mut c = Commits::new(k);
        for &(e, t) in pairs {
            c.push(e, t);
        }
        c
    }

    #[test]
    fn replay_starts_at_the_parents_ack() {
        let c = commits(&[(1, 100), (2, 200)], 1);
        assert_eq!(c.replay_bound(1, 1), 100);
        assert_eq!(c.replay_bound(2, 1), 200);
        assert_eq!(c.replay_bound(0, 1), 0);
        assert_eq!(c.replay_bound(7, 1), 0);
    }

    #[test]
    fn with_k_in_flight_replay_starts_at_the_kth_ancestors_ack() {
        let c = commits(&[(1, 100), (3, 200), (4, 300)], 3);
        assert_eq!(c.replay_bound(4, 2), 200);
        assert_eq!(c.replay_bound(3, 2), 100);
        // The chain reaches back past the first commit: everything.
        assert_eq!(c.replay_bound(1, 2), 0);
        assert_eq!(c.replay_bound(4, 3), 100);
    }

    /// The record does not grow with uptime, and still answers for the
    /// newest commit's parent with k in flight.
    #[test]
    fn the_commit_record_stays_bounded() {
        for k in [1u64, 2, 4] {
            let mut c = Commits::new(k);
            for e in 1..=100_000u64 {
                c.push(e, e * 10);
            }
            assert!(c.len() <= k as usize + 1, "k {k}: {} commits kept", c.len());
            // Promoting 100000 (parent 99999): the (k-1)-th commit before it.
            assert_eq!(c.replay_bound(99_999, k), (100_000 - k) * 10, "k {k}");
        }
    }
}
