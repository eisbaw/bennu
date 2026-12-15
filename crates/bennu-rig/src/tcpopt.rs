//! The replication stream's TCP state (TASK-0148): `TCP_INFO` for the
//! waterlevel samples (the retransmission timer and its backoff), read
//! with plain `getsockopt`.

use std::os::fd::RawFd;

use crate::rig::Result;

unsafe extern "C" {
    fn getsockopt(fd: i32, level: i32, name: i32, val: *mut u8, len: *mut u32) -> i32;
    fn setsockopt(fd: i32, level: i32, name: i32, val: *const u8, len: u32) -> i32;
}

const IPPROTO_TCP: i32 = 6;
const TCP_INFO: i32 = 11;
const TCP_THIN_LINEAR_TIMEOUTS: i32 = 16;
const TCP_RTO_MAX_MS: i32 = 44;
const TCP_RTO_MIN_US: i32 = 45;

/// The replication link's retransmission timer floor. Linux's default
/// floor (200 ms) is sized for WAN paths and delayed acks; on the
/// sub-millisecond replication link it is the whole cost of a lost
/// segment, and it doubles per loss in a row, so a burst that eats a few
/// retransmissions in a row held the stream for 10 s or more (TASK-0148).
/// Kept above the peer's delayed-ack timer (40 ms at least): at 10 ms a
/// clear link retransmitted spuriously (4-8 per run) and its hold p99
/// rose from 6-10 to 36-44 ms.
pub const RTO_MIN: std::time::Duration = std::time::Duration::from_millis(50);
/// The ceiling of the backed-off timer: the kernel's smallest allowed
/// (`TCP_RTO_MAX_MS` takes 1000 to 120000 ms).
pub const RTO_MAX_MS: u32 = 1000;

fn set(fd: RawFd, name: i32, what: &str, v: u32) -> Result<()> {
    let b = v.to_ne_bytes();
    // SAFETY: setsockopt reads `len` bytes of `b`.
    let r = unsafe { setsockopt(fd, IPPROTO_TCP, name, b.as_ptr(), b.len() as u32) };
    if r != 0 {
        return Err(format!("{what} {v}: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// Bound how long the replication stream waits to retransmit, on either
/// end: [`RTO_MIN`] floor, [`RTO_MAX_MS`] ceiling, and linear (not
/// doubling) timeouts for the first retransmissions while few segments
/// are in flight (thin streams: an ack line, a batch's tail). No user
/// timeout: a stall never ends the connection, and so never a role.
pub fn tune_replication(fd: RawFd) -> Result<()> {
    let min_us = u32::try_from(RTO_MIN.as_micros()).map_err(|e| e.to_string())?;
    set(fd, TCP_RTO_MIN_US, "TCP_RTO_MIN_US", min_us)?;
    set(fd, TCP_RTO_MAX_MS, "TCP_RTO_MAX_MS", RTO_MAX_MS)?;
    set(fd, TCP_THIN_LINEAR_TIMEOUTS, "TCP_THIN_LINEAR_TIMEOUTS", 1)
}

/// The fields of `struct tcp_info` (linux/tcp.h) the samples report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Info {
    /// Retransmissions of the head segment in a row (`tcpi_retransmits`).
    pub retransmits: u8,
    /// Exponential backoff of the retransmission timer (`tcpi_backoff`).
    pub backoff: u8,
    /// The current retransmission timeout, us (`tcpi_rto`).
    pub rto_us: u32,
    /// Segments sent and not acked (`tcpi_unacked`).
    pub unacked: u32,
    /// Since the last ack received, ms (`tcpi_last_ack_recv`).
    pub last_ack_recv_ms: u32,
    /// Retransmissions over the connection (`tcpi_total_retrans`).
    pub total_retrans: u32,
}

/// The [`Info`] of a raw `struct tcp_info` (at least 104 bytes). Pure.
pub fn parse(b: &[u8]) -> Result<Info> {
    if b.len() < 104 {
        return Err(format!("tcp_info: {} bytes, want at least 104", b.len()));
    }
    let u32_at = |o: usize| u32::from_ne_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    Ok(Info {
        retransmits: b[2],
        backoff: b[4],
        rto_us: u32_at(8),
        unacked: u32_at(24),
        last_ack_recv_ms: u32_at(56),
        total_retrans: u32_at(100),
    })
}

/// `TCP_INFO` of the TCP socket `fd`.
pub fn info(fd: RawFd) -> Result<Info> {
    let mut buf = [0u8; 256];
    let mut len = buf.len() as u32;
    // SAFETY: getsockopt writes at most `len` bytes into `buf`.
    let r = unsafe { getsockopt(fd, IPPROTO_TCP, TCP_INFO, buf.as_mut_ptr(), &mut len) };
    if r != 0 {
        return Err(format!("TCP_INFO: {}", std::io::Error::last_os_error()));
    }
    parse(&buf[..len as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_come_from_their_offsets() {
        let mut b = [0u8; 104];
        b[2] = 3;
        b[4] = 5;
        b[8..12].copy_from_slice(&6_400_000u32.to_ne_bytes());
        b[24..28].copy_from_slice(&7u32.to_ne_bytes());
        b[56..60].copy_from_slice(&900u32.to_ne_bytes());
        b[100..104].copy_from_slice(&42u32.to_ne_bytes());
        let i = parse(&b).unwrap();
        assert_eq!((i.retransmits, i.backoff, i.rto_us), (3, 5, 6_400_000));
        assert_eq!(
            (i.unacked, i.last_ack_recv_ms, i.total_retrans),
            (7, 900, 42)
        );
        assert!(parse(&b[..103]).is_err());
    }

    #[test]
    fn a_live_socket_reports_its_timer() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let s = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let i = info(std::os::fd::AsRawFd::as_raw_fd(&s)).unwrap();
        // The kernel's floor is 200 ms unless something lowered it.
        assert!(i.rto_us >= 200_000, "{i:?}");
    }

    #[test]
    fn a_tuned_socket_retransmits_under_the_default_floor() {
        use std::io::{Read, Write};
        use std::os::fd::AsRawFd;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut s = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        tune_replication(s.as_raw_fd()).unwrap();
        let (mut peer, _) = l.accept().unwrap();
        // The handshake's sample set the variance under the default floor;
        // it decays as round trips come in (a few dozen on loopback).
        for _ in 0..200 {
            s.write_all(b"x").unwrap();
            peer.read_exact(&mut [0u8; 1]).unwrap();
            peer.write_all(b"y").unwrap();
            s.read_exact(&mut [0u8; 1]).unwrap();
        }
        let i = info(s.as_raw_fd()).unwrap();
        assert!(i.rto_us < 200_000, "{i:?}");
    }
}
