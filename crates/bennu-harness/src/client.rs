//! The acceptance client: one TCP connection, numbered transactions sent one
//! at a time, every event appended to the client log. It never reconnects:
//! a failover that needs a new connection is a FAIL, and the log says why
//! the connection ended.
//!
//! Every reply is acknowledged at the TCP level at once (`TCP_QUICKACK`),
//! not piggybacked on the next transaction 10 ms later. Then between
//! transactions the guest holds no unacknowledged data, and a guest that
//! moved hosts has no TCP retransmit of its own to send: only an announce
//! (or the client's own traffic reaching it) tells the switch where it is.
//! With delayed ACKs that retransmit relearned the switch about 200 ms
//! after a migration and masked a missing announce.

use std::io::{self, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use bennu_wire::{Error as WireError, Frame, RecordSummary, TxnId};

use crate::client_log::{ClientEvent, ClientLogHeader, EndReason};
use crate::text::now_ns;

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub server: String,
    pub nonce: u64,
    /// Transactions to send; sequence numbers run 1..=count.
    pub count: u64,
    /// Pause after each ACK before the next TXN.
    pub interval: Duration,
    pub payload_bytes: usize,
    /// Longest wait for one reply, failover included. Longer is a FAIL.
    pub reply_timeout: Duration,
    pub connect_timeout: Duration,
    /// Send nothing after this ack until a file exists; see [`Hold`].
    pub hold: Option<Hold>,
}

/// A pause in the workload the rig controls: after the ack of seq
/// `after_ack` the client sends nothing until `release` exists. With every
/// reply ACKed at once, the guest then has nothing in flight and nothing
/// of its own to send, so a rig can move it while it is quiet. Bounded by
/// [`HOLD_LIMIT`]; a hold that is never released ends the run `io`.
#[derive(Debug, Clone)]
pub struct Hold {
    pub after_ack: u64,
    pub release: std::path::PathBuf,
}

pub const HOLD_LIMIT: Duration = Duration::from_secs(60);

/// How the client ACKs replies at the TCP level, for run artifacts: at once
/// (`TCP_QUICKACK`), see the module doc.
pub const ACK_POLICY: &str = "quickack";

/// Deterministic payload for a transaction: splitmix64 seeded from the ID,
/// so a failing run's payloads can be regenerated from its log.
pub fn payload(id: TxnId, len: usize) -> Vec<u8> {
    let mut state = id.nonce ^ id.seq.rotate_left(32);
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        out.extend_from_slice(&(z ^ (z >> 31)).to_le_bytes());
    }
    out.truncate(len);
    out
}

/// Run the client, writing the log to `log` (flushed after every line).
/// Returns how the run ended; `Err` only if the log itself cannot be
/// written, since a run without evidence must not look like one with it.
pub fn run<W: Write>(cfg: &ClientConfig, log: &mut W) -> io::Result<EndReason> {
    let header = ClientLogHeader {
        nonce: cfg.nonce,
        server: cfg.server.clone(),
        count: cfg.count,
        payload_bytes: cfg.payload_bytes as u64,
        interval_ns: duration_ns(cfg.interval),
        reply_timeout_ns: duration_ns(cfg.reply_timeout),
    };
    log.write_all(header.render().as_bytes())?;
    log.flush()?;
    let mut emit = |e: ClientEvent| -> io::Result<()> {
        log.write_all(e.line().as_bytes())?;
        log.flush()
    };
    let (reason, detail) = match connect(cfg) {
        Err(detail) => (EndReason::ConnectFailed, detail),
        Ok(mut stream) => {
            emit(ClientEvent::Connect { t: now_ns() })?;
            transact(cfg, &mut stream, &mut emit)?
        }
    };
    emit(ClientEvent::End {
        t: now_ns(),
        reason,
        detail,
    })?;
    Ok(reason)
}

fn duration_ns(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

fn connect(cfg: &ClientConfig) -> Result<TcpStream, String> {
    let addr = cfg
        .server
        .to_socket_addrs()
        .map_err(|e| format!("resolve {}: {e}", cfg.server))?
        .next()
        .ok_or_else(|| format!("resolve {}: no address", cfg.server))?;
    let s = TcpStream::connect_timeout(&addr, cfg.connect_timeout)
        .map_err(|e| format!("connect {addr}: {e}"))?;
    // Small request/reply frames: Nagle would add delay to every reply.
    s.set_nodelay(true)
        .map_err(|e| format!("set TCP_NODELAY: {e}"))?;
    s.set_read_timeout(Some(cfg.reply_timeout))
        .map_err(|e| format!("set read timeout: {e}"))?;
    s.set_write_timeout(Some(cfg.reply_timeout))
        .map_err(|e| format!("set write timeout: {e}"))?;
    Ok(s)
}

fn transact(
    cfg: &ClientConfig,
    stream: &mut TcpStream,
    emit: &mut impl FnMut(ClientEvent) -> io::Result<()>,
) -> io::Result<(EndReason, String)> {
    for seq in 1..=cfg.count {
        let id = TxnId {
            nonce: cfg.nonce,
            seq,
        };
        let payload = payload(id, cfg.payload_bytes);
        let checksum = bennu_wire::record_checksum(id, &payload);
        emit(ClientEvent::Send {
            t: now_ns(),
            seq,
            checksum,
        })?;
        let txn = Frame::Txn {
            id,
            checksum,
            payload,
        };
        if let Err(e) = bennu_wire::write_frame(stream, &txn) {
            return Ok(classify(seq, "send", e));
        }
        match bennu_wire::read_frame(stream) {
            Ok(Some(Frame::Ack(got))) if got == (RecordSummary { id, checksum }) => {
                if let Err(e) = quickack(stream) {
                    return Ok((EndReason::Io, format!("seq {seq}: set TCP_QUICKACK: {e}")));
                }
                emit(ClientEvent::Ack {
                    t: now_ns(),
                    seq,
                    checksum,
                })?;
            }
            Ok(Some(Frame::Ack(got))) => {
                return Ok((
                    EndReason::Protocol,
                    format!(
                        "seq {seq}: ACK for {} {:08x} does not match TXN {id} {checksum:08x}",
                        got.id, got.checksum
                    ),
                ));
            }
            Ok(Some(Frame::Error(m))) => {
                return Ok((
                    EndReason::Protocol,
                    format!("seq {seq}: server refused: {m}"),
                ));
            }
            Ok(Some(other)) => {
                return Ok((
                    EndReason::Protocol,
                    format!("seq {seq}: unexpected reply {other:?}"),
                ));
            }
            Ok(None) => {
                return Ok((
                    EndReason::Closed,
                    format!("seq {seq}: peer closed before replying"),
                ));
            }
            Err(e) => return Ok(classify(seq, "reply", e)),
        }
        if let Some(h) = cfg.hold.as_ref().filter(|h| h.after_ack == seq)
            && let Err(detail) = wait_release(h)
        {
            return Ok((EndReason::Io, format!("seq {seq}: {detail}")));
        }
        if seq < cfg.count {
            std::thread::sleep(cfg.interval);
        }
    }
    Ok((EndReason::Done, String::new()))
}

fn classify(seq: u64, what: &str, e: WireError) -> (EndReason, String) {
    let detail = format!("seq {seq}: {what}: {e}");
    let reason = match &e {
        WireError::Protocol(_) => EndReason::Protocol,
        WireError::Io(io) => match io.kind() {
            io::ErrorKind::ConnectionReset => EndReason::Reset,
            io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe => EndReason::Closed,
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => EndReason::Timeout,
            _ => EndReason::Io,
        },
    };
    (reason, detail)
}

/// Wait until the hold's release file exists, at most [`HOLD_LIMIT`].
fn wait_release(h: &Hold) -> Result<(), String> {
    let deadline = std::time::Instant::now() + HOLD_LIMIT;
    while !h.release.exists() {
        if std::time::Instant::now() > deadline {
            return Err(format!(
                "hold not released: {} absent after {HOLD_LIMIT:?}",
                h.release.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Send any pending TCP ACK now and ACK the next segments at once.
/// Linux clears `TCP_QUICKACK` on its own, so it is set again after every
/// reply. std has no binding for it; this is the one `setsockopt`.
fn quickack(s: &TcpStream) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // <netinet/in.h> IPPROTO_TCP, <netinet/tcp.h> TCP_QUICKACK (Linux).
    const IPPROTO_TCP: i32 = 6;
    const TCP_QUICKACK: i32 = 12;
    unsafe extern "C" {
        fn setsockopt(fd: i32, level: i32, name: i32, val: *const i32, len: u32) -> i32;
    }
    let one: i32 = 1;
    // SAFETY: a valid open socket fd, a pointer to a live i32 and its size.
    let r = unsafe {
        setsockopt(
            s.as_raw_fd(),
            IPPROTO_TCP,
            TCP_QUICKACK,
            &one,
            size_of::<i32>() as u32,
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_is_deterministic_and_id_dependent() {
        let id = |seq| TxnId { nonce: 7, seq };
        assert_eq!(payload(id(1), 13), payload(id(1), 13));
        assert_eq!(payload(id(1), 13).len(), 13);
        assert_ne!(payload(id(1), 16), payload(id(2), 16));
        assert_eq!(payload(id(1), 0), Vec::<u8>::new());
    }
}
