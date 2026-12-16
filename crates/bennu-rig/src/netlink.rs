//! rtnetlink driver for the output gate (`sch_plug`): one socket kept open
//! per gate, so `block`, `release` and the stats read are a syscall pair
//! each instead of an `nsenter` + `tc` process spawn (about 4 ms each,
//! hyp H-4ab51b6f). The socket works in the network namespace of the
//! process that opens it: the supervisor runs inside the primary's.
//!
//! Pure part: message builders and parsers (unit-tested). IO part:
//! [`Rtnl`], four libc calls (std has no netlink binding).
//!
//! Messages, as `tc qdisc change dev D root plug block` and
//! `tc -s qdisc show dev D` send them: `RTM_NEWQDISC` without
//! `NLM_F_CREATE` on parent `TC_H_ROOT`, handle 0 (the kernel then changes
//! the existing root qdisc, after checking `TCA_KIND` matches), with
//! `TCA_OPTIONS` = `struct tc_plug_qopt { int action; u32 limit; }`;
//! the stats come from an `RTM_GETQDISC` dump (as `tc -s qdisc show`; a
//! plain get on the root got no reply on kernel 7.3): one `RTM_NEWQDISC`
//! per qdisc, with `TCA_KIND` and `TCA_STATS2`, then `NLMSG_DONE`.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use crate::gate::Stats;

/// `<linux/netlink.h>`, `<linux/rtnetlink.h>`, `<linux/pkt_sched.h>`,
/// `<linux/gen_stats.h>`.
const AF_NETLINK: i32 = 16;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0o2_000_000;
const NETLINK_ROUTE: i32 = 0;
/// `<sched.h>`.
const CLONE_NEWNET: i32 = 0x4000_0000;
pub(crate) const NLM_F_REQUEST: u16 = 1;
pub(crate) const NLM_F_ACK: u16 = 4;
const NLM_F_DUMP: u16 = 0x300;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
pub(crate) const RTM_NEWQDISC: u16 = 36;
const RTM_GETQDISC: u16 = 38;
const TC_H_ROOT: u32 = 0xFFFF_FFFF;
pub(crate) const TCA_KIND: u16 = 1;
pub(crate) const TCA_OPTIONS: u16 = 2;
const TCA_STATS2: u16 = 7;
const TCA_STATS_BASIC: u16 = 1;
const TCA_STATS_QUEUE: u16 = 3;
/// `NLA_F_NESTED | NLA_F_NET_BYTEORDER`, masked off attribute types.
const NLA_TYPE_MASK: u16 = 0x3FFF;
const NLMSG_HDR: usize = 16;
const TCMSG: usize = 20;

/// `sch_plug` actions (`TCQ_PLUG_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlugAction {
    Buffer = 0,
    ReleaseOne = 1,
    ReleaseIndefinite = 2,
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

pub(crate) fn push_attr(buf: &mut Vec<u8>, kind: u16, data: &[u8]) {
    let len = 4 + data.len();
    buf.extend_from_slice(&(len as u16).to_ne_bytes());
    buf.extend_from_slice(&kind.to_ne_bytes());
    buf.extend_from_slice(data);
    buf.resize(align4(buf.len()), 0);
}

/// A qdisc request on `ifindex` under `parent` (handle 0: whatever qdisc
/// sits there); `attrs` after the tcmsg.
pub(crate) fn qdisc_msg(
    kind: u16,
    flags: u16,
    seq: u32,
    ifindex: u32,
    parent: u32,
    handle: u32,
    attrs: &[u8],
) -> Vec<u8> {
    let mut m = Vec::with_capacity(NLMSG_HDR + TCMSG + attrs.len());
    let len = (NLMSG_HDR + TCMSG + attrs.len()) as u32;
    m.extend_from_slice(&len.to_ne_bytes());
    m.extend_from_slice(&kind.to_ne_bytes());
    m.extend_from_slice(&flags.to_ne_bytes());
    m.extend_from_slice(&seq.to_ne_bytes());
    m.extend_from_slice(&0u32.to_ne_bytes()); // pid: the kernel
    // tcmsg: family AF_UNSPEC, pads, ifindex, handle, parent, info 0
    m.extend_from_slice(&[0, 0, 0, 0]);
    m.extend_from_slice(&(ifindex as i32).to_ne_bytes());
    m.extend_from_slice(&handle.to_ne_bytes());
    m.extend_from_slice(&parent.to_ne_bytes());
    m.extend_from_slice(&0u32.to_ne_bytes());
    m.extend_from_slice(attrs);
    m
}

/// `tc qdisc change dev <ifindex> root plug <action>`, with an ack.
pub fn plug_change_msg(seq: u32, ifindex: u32, action: PlugAction) -> Vec<u8> {
    let mut attrs = Vec::new();
    push_attr(&mut attrs, TCA_KIND, b"plug\0");
    let mut opt = Vec::with_capacity(8);
    opt.extend_from_slice(&(action as i32).to_ne_bytes());
    opt.extend_from_slice(&0u32.to_ne_bytes()); // limit: read by TCQ_PLUG_LIMIT only
    push_attr(&mut attrs, TCA_OPTIONS, &opt);
    qdisc_msg(
        RTM_NEWQDISC,
        NLM_F_REQUEST | NLM_F_ACK,
        seq,
        ifindex,
        TC_H_ROOT,
        0,
        &attrs,
    )
}

/// Dump the qdiscs (of `ifindex`, as `tc` asks) with their stats.
pub fn dump_msg(seq: u32, ifindex: u32) -> Vec<u8> {
    qdisc_msg(
        RTM_GETQDISC,
        NLM_F_REQUEST | NLM_F_DUMP,
        seq,
        ifindex,
        0,
        0,
        &[],
    )
}

/// Whether `buf` ends the reply to `seq` (an error or `NLMSG_DONE`).
pub fn reply_done(buf: &[u8], seq: u32) -> Result<bool, String> {
    Ok(messages(buf)?
        .iter()
        .any(|(k, s, _)| *s == seq && (*k == NLMSG_DONE || *k == NLMSG_ERROR)))
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// One netlink message: `(type, seq, payload)`.
type Message<'a> = (u16, u32, &'a [u8]);

/// The netlink messages in `buf`.
fn messages(buf: &[u8]) -> Result<Vec<Message<'_>>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < buf.len() {
        let len = u32_at(buf, i).ok_or("netlink: truncated header")? as usize;
        if len < NLMSG_HDR || i + len > buf.len() {
            return Err(format!(
                "netlink: message length {len} at {i} of {}",
                buf.len()
            ));
        }
        let kind = u16_at(buf, i + 4).ok_or("netlink: truncated header")?;
        let seq = u32_at(buf, i + 8).ok_or("netlink: truncated header")?;
        out.push((kind, seq, &buf[i + NLMSG_HDR..i + len]));
        i += align4(len);
    }
    Ok(out)
}

/// The attributes in `b`: `(type, data)`.
fn attrs(mut b: &[u8]) -> Result<Vec<(u16, &[u8])>, String> {
    let mut out = Vec::new();
    while b.len() >= 4 {
        let len = u16_at(b, 0).expect("4 bytes") as usize;
        let kind = u16_at(b, 2).expect("4 bytes") & NLA_TYPE_MASK;
        if len < 4 || len > b.len() {
            return Err(format!("netlink: attribute length {len} of {}", b.len()));
        }
        out.push((kind, &b[4..len]));
        b = &b[align4(len).min(b.len())..];
    }
    Ok(out)
}

/// An `NLMSG_ERROR` payload: 0 is the ack, otherwise `-errno`.
fn error_of(payload: &[u8]) -> Result<i32, String> {
    u32_at(payload, 0)
        .map(|e| e as i32)
        .ok_or_else(|| "netlink: truncated error message".to_string())
}

/// Check the reply to request `seq` is a plain ack.
pub fn parse_ack(buf: &[u8], seq: u32) -> Result<(), String> {
    for (kind, s, payload) in messages(buf)? {
        if s != seq {
            continue;
        }
        if kind == NLMSG_ERROR {
            return match error_of(payload)? {
                0 => Ok(()),
                e => Err(format!("netlink: {}", io::Error::from_raw_os_error(-e))),
            };
        }
    }
    Err(format!("netlink: no ack for request {seq}"))
}

/// The counters of the root qdisc of `ifindex` from the dump replying to
/// request `seq`. Fails unless that qdisc is a plug, so a gate that was
/// replaced is not read as empty.
pub fn parse_stats(buf: &[u8], seq: u32, ifindex: u32) -> Result<Stats, String> {
    for (kind, s, payload) in messages(buf)? {
        if s != seq || kind == NLMSG_DONE {
            continue;
        }
        if kind == NLMSG_ERROR {
            let e = error_of(payload)?;
            return Err(format!(
                "netlink: get root qdisc: {}",
                io::Error::from_raw_os_error(-e)
            ));
        }
        if kind != RTM_NEWQDISC || payload.len() < TCMSG {
            return Err(format!("netlink: unexpected reply type {kind}"));
        }
        // tcmsg: ifindex at 4, parent at 12.
        if u32_at(payload, 4) != Some(ifindex) || u32_at(payload, 12) != Some(TC_H_ROOT) {
            continue;
        }
        let top = attrs(&payload[TCMSG..])?;
        let qkind = top
            .iter()
            .find(|(k, _)| *k == TCA_KIND)
            .map(|(_, d)| {
                String::from_utf8_lossy(d)
                    .trim_end_matches('\0')
                    .to_string()
            })
            .ok_or("netlink: qdisc without TCA_KIND")?;
        if qkind != "plug" {
            return Err(format!("root qdisc is not a plug: {qkind}"));
        }
        let stats2 = top
            .iter()
            .find(|(k, _)| *k == TCA_STATS2)
            .map(|(_, d)| *d)
            .ok_or("netlink: plug without TCA_STATS2")?;
        let inner = attrs(stats2)?;
        let get = |k: u16| {
            inner
                .iter()
                .find(|(t, _)| *t == k)
                .map(|(_, d)| *d)
                .ok_or_else(|| format!("netlink: TCA_STATS2 without attribute {k}"))
        };
        let basic = get(TCA_STATS_BASIC)?;
        let queue = get(TCA_STATS_QUEUE)?;
        let q = |i: usize| u32_at(queue, i * 4).ok_or("netlink: short gnet_stats_queue");
        return Ok(Stats {
            // gnet_stats_basic { u64 bytes; u32 packets; }
            sent_pkts: u64::from(u32_at(basic, 8).ok_or("netlink: short gnet_stats_basic")?),
            // gnet_stats_queue { qlen, backlog, drops, requeues, overlimits }
            backlog_pkts: u64::from(q(0)?),
            backlog_bytes: u64::from(q(1)?),
            dropped: u64::from(q(2)?),
        });
    }
    Err(format!(
        "netlink: no root qdisc on ifindex {ifindex} in the reply to request {seq}"
    ))
}

unsafe extern "C" {
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn if_nametoindex(name: *const std::ffi::c_char) -> u32;
    fn setns(fd: i32, nstype: i32) -> i32;
}

/// One rtnetlink socket driving the plug on one device.
pub struct Rtnl {
    fd: OwnedFd,
    ifindex: u32,
    seq: u32,
    buf: Vec<u8>,
}

impl Rtnl {
    /// Open a socket in this process's network namespace for device `dev`.
    pub fn open(dev: &str) -> Result<Rtnl, String> {
        let name = CString::new(dev).map_err(|e| format!("{dev}: {e}"))?;
        // SAFETY: a NUL-terminated name; the result is checked.
        let ifindex = unsafe { if_nametoindex(name.as_ptr()) };
        if ifindex == 0 {
            return Err(format!("{dev}: {}", io::Error::last_os_error()));
        }
        // SAFETY: plain socket(2); the result is checked and owned below.
        let fd = unsafe { socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE) };
        if fd < 0 {
            return Err(format!("netlink socket: {}", io::Error::last_os_error()));
        }
        Ok(Rtnl {
            // SAFETY: a fresh fd nothing else owns.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            ifindex,
            seq: 0,
            buf: vec![0; 64 * 1024],
        })
    }

    /// Send one request and read reply datagrams into `buf` until `done`
    /// says the reply is whole. Returns the request's seq and the bytes
    /// read.
    fn roundtrip(
        &mut self,
        make: impl FnOnce(u32, u32) -> Vec<u8>,
        done: impl Fn(&[u8], u32) -> Result<bool, String>,
    ) -> Result<(u32, usize), String> {
        self.seq = self.seq.wrapping_add(1);
        let msg = make(self.seq, self.ifindex);
        let fd = self.fd.as_raw_fd();
        // SAFETY: `msg` is valid for its length.
        let n = unsafe { send(fd, msg.as_ptr(), msg.len(), 0) };
        if n != msg.len() as isize {
            return Err(format!("netlink send: {}", io::Error::last_os_error()));
        }
        let mut len = 0;
        loop {
            let room = &mut self.buf[len..];
            if room.is_empty() {
                return Err("netlink: reply larger than the buffer".into());
            }
            // SAFETY: `room` is valid and writable for its length.
            let n = unsafe { recv(fd, room.as_mut_ptr(), room.len(), 0) };
            if n < 0 {
                return Err(format!("netlink recv: {}", io::Error::last_os_error()));
            }
            let chunk = &self.buf[len..len + n as usize];
            len += n as usize;
            if done(chunk, self.seq)? {
                return Ok((self.seq, len));
            }
        }
    }

    pub fn change(&mut self, action: PlugAction) -> Result<(), String> {
        // The ack is one datagram.
        let (seq, n) = self.roundtrip(|s, i| plug_change_msg(s, i, action), |_, _| Ok(true))?;
        parse_ack(&self.buf[..n], seq).map_err(|e| format!("plug {action:?}: {e}"))
    }

    pub fn stats(&mut self) -> Result<Stats, String> {
        let (seq, n) = self.roundtrip(dump_msg, reply_done)?;
        parse_stats(&self.buf[..n], seq, self.ifindex)
    }

    /// Open a socket for device `dev` in the network namespace of process
    /// `pid` (a rig namespace holder): a helper thread enters that
    /// namespace, opens the socket and looks `dev` up there, and ends. A
    /// socket stays in the namespace it was opened in.
    pub fn open_in(pid: u32, dev: &str) -> Result<Rtnl, String> {
        let name = dev.to_string();
        std::thread::spawn(move || {
            let path = format!("/proc/{pid}/ns/net");
            let ns = std::fs::File::open(&path).map_err(|e| format!("{path}: {e}"))?;
            // SAFETY: setns(2) on an open namespace fd; affects this
            // thread only, which ends right after.
            if unsafe { setns(ns.as_raw_fd(), CLONE_NEWNET) } != 0 {
                return Err(format!("setns {path}: {}", io::Error::last_os_error()));
            }
            Rtnl::open(&name)
        })
        .join()
        .map_err(|_| format!("open netlink for {dev} in {pid}: thread panicked"))?
    }

    /// Change the netem qdiscs `(parent, handle, netem)` of this device,
    /// all in one datagram; returns once each is acked. The kernel applies
    /// a request inside `send`, so the change has taken effect when this
    /// returns.
    pub fn netem(
        &mut self,
        changes: &[(u32, u32, crate::netem::Netem)],
        limit: u32,
    ) -> Result<(), String> {
        let mut msg = Vec::new();
        let mut seqs = Vec::new();
        for (parent, handle, n) in changes {
            self.seq = self.seq.wrapping_add(1);
            seqs.push(self.seq);
            msg.extend(crate::netem::change_msg(
                self.seq,
                self.ifindex,
                *parent,
                *handle,
                n,
                limit,
            ));
        }
        let fd = self.fd.as_raw_fd();
        // SAFETY: `msg` is valid for its length.
        let n = unsafe { send(fd, msg.as_ptr(), msg.len(), 0) };
        if n != msg.len() as isize {
            return Err(format!("netlink send: {}", io::Error::last_os_error()));
        }
        // One ack per request; they may come in one datagram or several.
        let mut len = 0;
        while !seqs
            .iter()
            .all(|&s| messages(&self.buf[..len]).is_ok_and(|m| m.iter().any(|(_, q, _)| *q == s)))
        {
            let room = &mut self.buf[len..];
            if room.is_empty() {
                return Err("netlink: acks larger than the buffer".into());
            }
            // SAFETY: `room` is valid and writable for its length.
            let n = unsafe { recv(fd, room.as_mut_ptr(), room.len(), 0) };
            if n < 0 {
                return Err(format!("netlink recv: {}", io::Error::last_os_error()));
            }
            len += n as usize;
        }
        for s in seqs {
            parse_ack(&self.buf[..len], s).map_err(|e| format!("netem change: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout `tc qdisc change dev D root plug block` uses: nlmsghdr,
    /// tcmsg on the root, TCA_KIND "plug", TCA_OPTIONS tc_plug_qopt.
    /// Whether the kernel takes it is shown on the rig, not here.
    #[test]
    fn change_message_matches_tc() {
        let m = plug_change_msg(7, 3, PlugAction::Buffer);
        assert_eq!(m.len(), 16 + 20 + 12 + 12);
        assert_eq!(u32_at(&m, 0), Some(m.len() as u32));
        assert_eq!(u16_at(&m, 4), Some(RTM_NEWQDISC));
        assert_eq!(u16_at(&m, 6), Some(NLM_F_REQUEST | NLM_F_ACK));
        assert_eq!(u32_at(&m, 8), Some(7));
        assert_eq!(u32_at(&m, 16 + 4), Some(3)); // ifindex
        assert_eq!(u32_at(&m, 16 + 12), Some(TC_H_ROOT)); // parent
        let a = attrs(&m[36..]).unwrap();
        assert_eq!(a[0], (TCA_KIND, &b"plug\0"[..]));
        assert_eq!(a[1].0, TCA_OPTIONS);
        assert_eq!(a[1].1, &[0, 0, 0, 0, 0, 0, 0, 0][..]);
        let r = plug_change_msg(8, 3, PlugAction::ReleaseOne);
        assert_eq!(&r[36 + 12 + 4..36 + 12 + 8], &1i32.to_ne_bytes()[..]);
    }

    fn reply(kind: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
        let mut m = Vec::new();
        m.extend_from_slice(&((16 + payload.len()) as u32).to_ne_bytes());
        m.extend_from_slice(&kind.to_ne_bytes());
        m.extend_from_slice(&0u16.to_ne_bytes());
        m.extend_from_slice(&seq.to_ne_bytes());
        m.extend_from_slice(&0u32.to_ne_bytes());
        m.extend_from_slice(payload);
        m
    }

    /// One dumped qdisc on `ifindex` under `parent`.
    fn qdisc(seq: u32, ifindex: u32, parent: u32, kind: &[u8], q: [u32; 3]) -> Vec<u8> {
        let [qlen, backlog, drops] = q;
        let mut p = vec![0u8; TCMSG];
        p[4..8].copy_from_slice(&ifindex.to_ne_bytes());
        p[12..16].copy_from_slice(&parent.to_ne_bytes());
        push_attr(&mut p, TCA_KIND, kind);
        let mut basic = Vec::new();
        basic.extend_from_slice(&2084u64.to_ne_bytes());
        basic.extend_from_slice(&2u32.to_ne_bytes());
        basic.extend_from_slice(&0u32.to_ne_bytes());
        let mut queue = Vec::new();
        for v in [qlen, backlog, drops, 0, 0] {
            queue.extend_from_slice(&v.to_ne_bytes());
        }
        let mut nested = Vec::new();
        push_attr(&mut nested, TCA_STATS_BASIC, &basic);
        push_attr(&mut nested, TCA_STATS_QUEUE, &queue);
        // The kernel sets NLA_F_NESTED on TCA_STATS2.
        push_attr(&mut p, TCA_STATS2 | 0x8000, &nested);
        reply(RTM_NEWQDISC, seq, &p)
    }

    #[test]
    fn parses_plug_stats() {
        // An ingress qdisc on the same device and a plug on another one
        // are skipped; the dump ends with NLMSG_DONE.
        let mut r = qdisc(5, 3, 0xFFFF_FFF1, b"ingress\0", [9, 9, 9]);
        r.extend(qdisc(5, 4, TC_H_ROOT, b"plug\0", [8, 8, 8]));
        r.extend(qdisc(5, 3, TC_H_ROOT, b"plug\0", [3, 3126, 7]));
        assert_eq!(reply_done(&r, 5), Ok(false));
        r.extend(reply(NLMSG_DONE, 5, &0i32.to_ne_bytes()));
        assert_eq!(reply_done(&r, 5), Ok(true));
        assert_eq!(
            parse_stats(&r, 5, 3).unwrap(),
            Stats {
                sent_pkts: 2,
                dropped: 7,
                backlog_bytes: 3126,
                backlog_pkts: 3
            }
        );
        let e = parse_stats(&qdisc(5, 3, TC_H_ROOT, b"noqueue\0", [0; 3]), 5, 3).unwrap_err();
        assert!(e.contains("not a plug: noqueue"), "{e}");
        assert!(parse_stats(&r, 6, 3).unwrap_err().contains("no root qdisc"));
        assert!(parse_stats(&r, 5, 7).unwrap_err().contains("no root qdisc"));
        let one = qdisc(5, 3, TC_H_ROOT, b"plug\0", [3, 3126, 7]);
        assert!(parse_stats(&one[..one.len() - 8], 5, 3).is_err());
    }

    #[test]
    fn ack_and_error() {
        let ok = reply(NLMSG_ERROR, 9, &0i32.to_ne_bytes());
        assert_eq!(parse_ack(&ok, 9), Ok(()));
        let enoent = reply(NLMSG_ERROR, 9, &(-2i32).to_ne_bytes());
        let e = parse_ack(&enoent, 9).unwrap_err();
        assert!(e.contains("No such file"), "{e}");
        assert!(parse_ack(&ok, 10).unwrap_err().contains("no ack"));
        assert_eq!(reply_done(&enoent, 9), Ok(true));
        let e = parse_stats(&enoent, 9, 3).unwrap_err();
        assert!(e.contains("get root qdisc"), "{e}");
    }
}

/// Against the kernel: run inside a network namespace whose `up` device
/// (10.9.9.1/24, no ARP) has a fresh root plug (`just netlink-check` sets
/// one up).
#[cfg(test)]
mod live {
    use super::*;
    use std::net::UdpSocket;
    use std::time::{Duration, Instant};

    /// The plug's backlog once it settles at `want` packets (release is
    /// asynchronous: the device drains in a softirq).
    fn settles(n: &mut Rtnl, want: u64) -> Stats {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let s = n.stats().unwrap();
            if s.backlog_pkts == want || Instant::now() > deadline {
                return s;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    #[ignore = "needs a namespace with a plug on 'up' (just netlink-check)"]
    fn drives_a_real_plug() {
        let mut n = Rtnl::open("up").unwrap();
        let udp = UdpSocket::bind("10.9.9.1:0").unwrap();
        let send = || udp.send_to(b"x", "10.9.9.2:9").unwrap();
        assert_eq!(settles(&mut n, 0).backlog_pkts, 0);
        // A fresh plug buffers: the datagram is held.
        send();
        assert_eq!(settles(&mut n, 1).backlog_pkts, 1);
        // Close the epoch, hold a second datagram in the next one, then
        // release one epoch: exactly the first datagram leaves.
        n.change(PlugAction::Buffer).unwrap();
        send();
        assert_eq!(settles(&mut n, 2).backlog_pkts, 2);
        n.change(PlugAction::ReleaseOne).unwrap();
        let s = settles(&mut n, 1);
        assert_eq!((s.backlog_pkts, s.sent_pkts, s.dropped), (1, 1, 0), "{s:?}");
        n.change(PlugAction::ReleaseIndefinite).unwrap();
        let s = settles(&mut n, 0);
        assert_eq!((s.backlog_pkts, s.sent_pkts), (0, 2), "{s:?}");
    }
}
