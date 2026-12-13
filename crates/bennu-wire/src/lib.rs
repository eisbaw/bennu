//! Transaction wire protocol v1 and the server's record store.
//!
//! The normative description is `acceptance/FORMATS.md`; this crate is the
//! one implementation of it. Pure framing ([`encode`], [`decode_body`]) is
//! kept apart from the IO helpers ([`read_frame`], [`write_frame`]) and the
//! server loop ([`serve_one`], [`serve`]).
//!
//! std only, so the guest transaction server can link it statically.

use std::collections::HashMap;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

pub mod crc32;
pub mod crc32c;
pub mod marker;

/// Protocol version carried in every frame.
pub const VERSION: u8 = 1;
/// Upper bound on the length field (version + kind + body), so a garbage
/// length fails fast instead of allocating gigabytes.
pub const MAX_FRAME_LEN: u32 = 16 << 20;
/// Most records one RECORDS frame can carry: version, kind and count take
/// 6 bytes, each record 20. A server holding more answers QUERY with ERROR.
pub const MAX_RECORDS: usize = (MAX_FRAME_LEN as usize - 6) / SUMMARY_LEN;

const KIND_TXN: u8 = 1;
const KIND_ACK: u8 = 2;
const KIND_QUERY: u8 = 3;
const KIND_RECORDS: u8 = 4;
const KIND_ERROR: u8 = 5;

/// Bytes of one record summary on the wire: nonce, seq, checksum.
const SUMMARY_LEN: usize = 8 + 8 + 4;

/// A transaction ID: the per-run nonce plus the client's sequence number.
/// Two runs never share a nonce, so a record left over from an earlier run
/// cannot stand in for one of this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TxnId {
    pub nonce: u64,
    pub seq: u64,
}

impl fmt::Display for TxnId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}:{}", self.nonce, self.seq)
    }
}

/// What an ACK and the ID query report per record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordSummary {
    pub id: TxnId,
    pub checksum: u32,
}

/// CRC-32 over `nonce (u64 BE) || seq (u64 BE) || payload`.
pub fn record_checksum(id: TxnId, payload: &[u8]) -> u32 {
    let mut crc = crc32::Crc32::new();
    crc.update(&id.nonce.to_be_bytes());
    crc.update(&id.seq.to_be_bytes());
    crc.update(payload);
    crc.finish()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// Client -> server: store this record, then ACK it.
    Txn {
        id: TxnId,
        checksum: u32,
        payload: Vec<u8>,
    },
    /// Server -> client: the record is stored.
    Ack(RecordSummary),
    /// Checker -> server: list every record held.
    Query,
    /// Server -> checker: reply to [`Frame::Query`], in insertion order.
    Records(Vec<RecordSummary>),
    /// Server -> peer: the request was refused; the server then closes.
    Error(String),
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Protocol(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Protocol(m) => write!(f, "protocol: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

fn protocol(msg: impl Into<String>) -> Error {
    Error::Protocol(msg.into())
}

/// Encode a frame including its 4-byte length prefix.
pub fn encode(frame: &Frame) -> Result<Vec<u8>, Error> {
    let mut body = vec![VERSION];
    match frame {
        Frame::Txn {
            id,
            checksum,
            payload,
        } => {
            body.push(KIND_TXN);
            put_summary(
                &mut body,
                RecordSummary {
                    id: *id,
                    checksum: *checksum,
                },
            );
            body.extend_from_slice(payload);
        }
        Frame::Ack(s) => {
            body.push(KIND_ACK);
            put_summary(&mut body, *s);
        }
        Frame::Query => body.push(KIND_QUERY),
        Frame::Records(rs) => {
            body.push(KIND_RECORDS);
            let count = u32::try_from(rs.len())
                .map_err(|_| protocol(format!("{} records exceed u32", rs.len())))?;
            body.extend_from_slice(&count.to_be_bytes());
            for s in rs {
                put_summary(&mut body, *s);
            }
        }
        Frame::Error(msg) => {
            body.push(KIND_ERROR);
            body.extend_from_slice(msg.as_bytes());
        }
    }
    let len = u32::try_from(body.len())
        .ok()
        .filter(|l| *l <= MAX_FRAME_LEN)
        .ok_or_else(|| {
            protocol(format!(
                "frame of {} bytes exceeds MAX_FRAME_LEN {MAX_FRAME_LEN}",
                body.len()
            ))
        })?;
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn put_summary(buf: &mut Vec<u8>, s: RecordSummary) {
    buf.extend_from_slice(&s.id.nonce.to_be_bytes());
    buf.extend_from_slice(&s.id.seq.to_be_bytes());
    buf.extend_from_slice(&s.checksum.to_be_bytes());
}

/// Decode the bytes after the length prefix (version, kind, body).
pub fn decode_body(buf: &[u8]) -> Result<Frame, Error> {
    let [version, kind, body @ ..] = buf else {
        return Err(protocol(format!(
            "frame of {} bytes has no version and kind",
            buf.len()
        )));
    };
    // ERROR keeps its layout in every version, so a peer can always read
    // why it was refused, even by a server of another version.
    if *version != VERSION && *kind != KIND_ERROR {
        return Err(protocol(format!(
            "unsupported protocol version {version} (this side speaks {VERSION})"
        )));
    }
    match *kind {
        KIND_TXN => {
            if body.len() < SUMMARY_LEN {
                return Err(protocol(format!("TXN body of {} bytes", body.len())));
            }
            let s = get_summary(&body[..SUMMARY_LEN]);
            Ok(Frame::Txn {
                id: s.id,
                checksum: s.checksum,
                payload: body[SUMMARY_LEN..].to_vec(),
            })
        }
        KIND_ACK => {
            if body.len() != SUMMARY_LEN {
                return Err(protocol(format!("ACK body of {} bytes", body.len())));
            }
            Ok(Frame::Ack(get_summary(body)))
        }
        KIND_QUERY => {
            if !body.is_empty() {
                return Err(protocol(format!("QUERY body of {} bytes", body.len())));
            }
            Ok(Frame::Query)
        }
        KIND_RECORDS => {
            let [a, b, c, d, rest @ ..] = body else {
                return Err(protocol("RECORDS body without count"));
            };
            let count = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
            if rest.len() != count * SUMMARY_LEN {
                return Err(protocol(format!(
                    "RECORDS count {count} but {} bytes of records",
                    rest.len()
                )));
            }
            Ok(Frame::Records(
                rest.as_chunks::<SUMMARY_LEN>()
                    .0
                    .iter()
                    .map(|c| get_summary(c))
                    .collect(),
            ))
        }
        KIND_ERROR => String::from_utf8(body.to_vec())
            .map(Frame::Error)
            .map_err(|_| protocol("ERROR text is not UTF-8")),
        other => Err(protocol(format!("unknown frame kind {other}"))),
    }
}

fn get_summary(b: &[u8]) -> RecordSummary {
    let u64_at = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().expect("8 bytes"));
    RecordSummary {
        id: TxnId {
            nonce: u64_at(0),
            seq: u64_at(8),
        },
        checksum: u32::from_be_bytes(b[16..20].try_into().expect("4 bytes")),
    }
}

pub fn write_frame<W: Write>(w: &mut W, frame: &Frame) -> Result<(), Error> {
    w.write_all(&encode(frame)?)?;
    w.flush()?;
    Ok(())
}

/// Read one frame. `Ok(None)` means the peer closed cleanly between frames;
/// a close inside a frame is an `UnexpectedEof` IO error.
pub fn read_frame<R: Read>(r: &mut R) -> Result<Option<Frame>, Error> {
    let mut len = [0u8; 4];
    let first = loop {
        match r.read(&mut len[..1]) {
            Ok(n) => break n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    };
    if first == 0 {
        return Ok(None);
    }
    r.read_exact(&mut len[1..])?;
    let len = u32::from_be_bytes(len);
    if len > MAX_FRAME_LEN {
        return Err(protocol(format!(
            "length field {len} exceeds MAX_FRAME_LEN {MAX_FRAME_LEN}"
        )));
    }
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf)?;
    decode_body(&buf).map(Some)
}

/// One stored record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRecord {
    pub id: TxnId,
    pub payload: Vec<u8>,
}

/// Records the server has acknowledged, in insertion order. Lives in guest
/// RAM in the RAM-only PoCs, so it survives failover only if the checkpoint
/// carried it.
#[derive(Debug, Default)]
pub struct Store {
    records: Vec<StoredRecord>,
    index: HashMap<TxnId, usize>,
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    /// Store a record. Re-sending an identical record is a no-op, so a
    /// retransmitted TXN gets the same ACK; the same ID with a different
    /// payload is refused.
    pub fn insert(&mut self, id: TxnId, payload: Vec<u8>) -> Result<(), String> {
        if let Some(&i) = self.index.get(&id) {
            return if self.records[i].payload == payload {
                Ok(())
            } else {
                Err(format!(
                    "transaction {id} already stored with another payload"
                ))
            };
        }
        self.index.insert(id, self.records.len());
        self.records.push(StoredRecord { id, payload });
        Ok(())
    }

    pub fn records(&self) -> &[StoredRecord] {
        &self.records
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Drop the newest record. Only test fakes use this, to plant the loss
    /// of the last acknowledged transaction.
    pub fn pop_last(&mut self) -> Option<StoredRecord> {
        let r = self.records.pop()?;
        self.index.remove(&r.id);
        Some(r)
    }

    /// Summaries for the ID query. Checksums are recomputed from the stored
    /// payload, so a record whose bytes changed (e.g. a bad restore) does
    /// not match what the client was acknowledged.
    pub fn summaries(&self) -> Vec<RecordSummary> {
        self.records
            .iter()
            .map(|r| RecordSummary {
                id: r.id,
                checksum: record_checksum(r.id, &r.payload),
            })
            .collect()
    }
}

/// Serve one request on `stream`. Returns `Ok(false)` when the peer closed
/// cleanly. A refused request is answered with an ERROR frame and returned
/// as an error, after which the caller closes the connection.
pub fn serve_one<S: Read + Write>(stream: &mut S, store: &Mutex<Store>) -> Result<bool, Error> {
    let frame = match read_frame(stream) {
        Ok(Some(f)) => f,
        Ok(None) => return Ok(false),
        // Tell the peer why before closing; an IO error has no peer to tell.
        Err(Error::Protocol(m)) => return refuse(stream, m),
        Err(e) => return Err(e),
    };
    let reply = match frame {
        Frame::Txn {
            id,
            checksum,
            payload,
        } => {
            let actual = record_checksum(id, &payload);
            if actual != checksum {
                Err(format!(
                    "transaction {id}: checksum {checksum:08x} does not match payload ({actual:08x})"
                ))
            } else {
                // Store before replying: the ACK promises the record is held.
                lock(store)
                    .insert(id, payload)
                    .map(|()| Frame::Ack(RecordSummary { id, checksum }))
            }
        }
        Frame::Query => Ok(Frame::Records(lock(store).summaries())),
        other => Err(format!(
            "unexpected frame from client: {}",
            kind_name(&other)
        )),
    };
    match reply {
        Ok(frame) => match encode(&frame) {
            Ok(bytes) => {
                stream.write_all(&bytes)?;
                stream.flush()?;
                Ok(true)
            }
            Err(e) => refuse(stream, e.to_string()),
        },
        Err(msg) => refuse(stream, msg),
    }
}

fn refuse<S: Write>(stream: &mut S, msg: String) -> Result<bool, Error> {
    // Best effort: the peer may already be gone; the error is returned anyway.
    let _ = write_frame(stream, &Frame::Error(msg.clone()));
    Err(Error::Protocol(msg))
}

fn lock(store: &Mutex<Store>) -> std::sync::MutexGuard<'_, Store> {
    store.lock().expect("record store mutex poisoned")
}

fn kind_name(frame: &Frame) -> &'static str {
    match frame {
        Frame::Txn { .. } => "TXN",
        Frame::Ack(_) => "ACK",
        Frame::Query => "QUERY",
        Frame::Records(_) => "RECORDS",
        Frame::Error(_) => "ERROR",
    }
}

/// Serve requests until the peer closes or a request is refused.
pub fn serve_connection<S: Read + Write>(
    stream: &mut S,
    store: &Mutex<Store>,
) -> Result<(), Error> {
    while serve_one(stream, store)? {}
    Ok(())
}

/// Accept connections forever, one thread each. Returns only if `accept`
/// fails. Per-connection errors are logged to stderr, not fatal.
pub fn serve(listener: TcpListener, store: Arc<Mutex<Store>>) -> io::Error {
    loop {
        let (mut stream, peer) = match listener.accept() {
            Ok(c) => c,
            Err(e) => return e,
        };
        let store = Arc::clone(&store);
        std::thread::spawn(move || {
            if let Err(e) = serve_connection(&mut stream, &store) {
                eprintln!("bennu-wire: connection from {peer}: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(seq: u64) -> TxnId {
        TxnId {
            nonce: 0x0123_4567_89ab_cdef,
            seq,
        }
    }

    fn round_trip(f: Frame) {
        let bytes = encode(&f).unwrap();
        let len = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        assert_eq!(len, bytes.len() - 4);
        assert_eq!(decode_body(&bytes[4..]).unwrap(), f);
        assert_eq!(read_frame(&mut &bytes[..]).unwrap(), Some(f));
    }

    #[test]
    fn every_frame_kind_round_trips() {
        round_trip(Frame::Txn {
            id: id(7),
            checksum: record_checksum(id(7), b"abc"),
            payload: b"abc".to_vec(),
        });
        round_trip(Frame::Txn {
            id: id(u64::MAX),
            checksum: 0,
            payload: vec![],
        });
        round_trip(Frame::Ack(RecordSummary {
            id: id(1),
            checksum: 0xdead_beef,
        }));
        round_trip(Frame::Query);
        round_trip(Frame::Records(vec![]));
        round_trip(Frame::Records(
            (1..5)
                .map(|s| RecordSummary {
                    id: id(s),
                    checksum: s as u32,
                })
                .collect(),
        ));
        round_trip(Frame::Error("no such thing: ü".into()));
    }

    #[test]
    fn layout_is_big_endian_with_version_and_kind() {
        let bytes = encode(&Frame::Ack(RecordSummary {
            id: TxnId { nonce: 1, seq: 2 },
            checksum: 3,
        }))
        .unwrap();
        let mut want = vec![0, 0, 0, 22, VERSION, KIND_ACK];
        want.extend_from_slice(&1u64.to_be_bytes());
        want.extend_from_slice(&2u64.to_be_bytes());
        want.extend_from_slice(&3u32.to_be_bytes());
        assert_eq!(bytes, want);
    }

    fn decode_err(buf: &[u8]) -> String {
        match decode_body(buf) {
            Err(Error::Protocol(m)) => m,
            other => panic!("expected protocol error, got {other:?}"),
        }
    }

    #[test]
    fn malformed_frames_are_rejected_with_reason() {
        assert!(decode_err(&[2, KIND_QUERY]).contains("unsupported protocol version 2"));
        assert!(decode_err(&[VERSION, 99]).contains("unknown frame kind 99"));
        assert!(decode_err(&[VERSION]).contains("no version and kind"));
        assert!(decode_err(&[VERSION, KIND_ACK, 0]).contains("ACK body of 1 bytes"));
        assert!(decode_err(&[VERSION, KIND_QUERY, 0]).contains("QUERY body"));
        assert!(decode_err(&[VERSION, KIND_RECORDS, 0, 0, 0, 1]).contains("RECORDS count 1"));
        assert!(decode_err(&[VERSION, KIND_TXN, 0]).contains("TXN body"));
        assert!(decode_err(&[VERSION, KIND_ERROR, 0xff]).contains("UTF-8"));
    }

    #[test]
    fn oversized_length_and_truncation_fail_fast() {
        let huge = (MAX_FRAME_LEN + 1).to_be_bytes();
        assert!(
            matches!(read_frame(&mut &huge[..]), Err(Error::Protocol(m)) if m.contains("exceeds"))
        );
        let bytes = encode(&Frame::Query).unwrap();
        let cut = &bytes[..bytes.len() - 1];
        assert!(
            matches!(read_frame(&mut &cut[..]), Err(Error::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof)
        );
        assert_eq!(read_frame(&mut &[][..]).unwrap(), None);
    }

    #[test]
    fn checksum_covers_nonce_seq_and_payload() {
        let base = record_checksum(id(1), b"x");
        assert_ne!(base, record_checksum(id(2), b"x"));
        assert_ne!(base, record_checksum(TxnId { nonce: 9, seq: 1 }, b"x"));
        assert_ne!(base, record_checksum(id(1), b"y"));
    }

    #[test]
    fn store_is_idempotent_and_refuses_conflicts() {
        let mut s = Store::new();
        s.insert(id(1), b"a".to_vec()).unwrap();
        s.insert(id(1), b"a".to_vec()).unwrap();
        assert_eq!(s.len(), 1);
        assert!(
            s.insert(id(1), b"b".to_vec())
                .unwrap_err()
                .contains("another payload")
        );
        s.insert(id(2), b"b".to_vec()).unwrap();
        assert_eq!(s.pop_last().unwrap().id, id(2));
        s.insert(id(2), b"c".to_vec()).unwrap();
        assert_eq!(s.summaries()[1].checksum, record_checksum(id(2), b"c"));
    }

    /// In-memory duplex stream: reads from `input`, collects writes.
    struct Duplex {
        input: io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }
    impl Read for Duplex {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.input.read(b)
        }
    }
    impl Write for Duplex {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.output.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn exchange(requests: &[Frame], store: &Mutex<Store>) -> (Result<(), Error>, Vec<Frame>) {
        let mut input = vec![];
        for r in requests {
            input.extend(encode(r).unwrap());
        }
        let mut d = Duplex {
            input: io::Cursor::new(input),
            output: vec![],
        };
        let res = serve_connection(&mut d, store);
        let mut out = &d.output[..];
        let mut replies = vec![];
        while let Some(f) = read_frame(&mut out).unwrap() {
            replies.push(f);
        }
        (res, replies)
    }

    #[test]
    fn server_acks_stored_records_and_answers_the_query() {
        let store = Mutex::new(Store::new());
        let txn = |s: u64| Frame::Txn {
            id: id(s),
            checksum: record_checksum(id(s), b"p"),
            payload: b"p".to_vec(),
        };
        let (res, replies) = exchange(&[txn(1), txn(2), Frame::Query], &store);
        res.unwrap();
        let sum = |s: u64| RecordSummary {
            id: id(s),
            checksum: record_checksum(id(s), b"p"),
        };
        assert_eq!(
            replies,
            vec![
                Frame::Ack(sum(1)),
                Frame::Ack(sum(2)),
                Frame::Records(vec![sum(1), sum(2)])
            ]
        );
    }

    #[test]
    fn server_refuses_a_bad_checksum_without_storing() {
        let store = Mutex::new(Store::new());
        let bad = Frame::Txn {
            id: id(1),
            checksum: 0,
            payload: b"p".to_vec(),
        };
        let (res, replies) = exchange(&[bad], &store);
        assert!(matches!(res, Err(Error::Protocol(m)) if m.contains("does not match payload")));
        assert!(matches!(&replies[..], [Frame::Error(m)] if m.contains("checksum")));
        assert!(lock(&store).is_empty());
    }

    #[test]
    fn server_refuses_frames_only_it_may_send() {
        let store = Mutex::new(Store::new());
        let (res, replies) = exchange(&[Frame::Records(vec![])], &store);
        assert!(matches!(res, Err(Error::Protocol(m)) if m.contains("RECORDS")));
        assert_eq!(replies.len(), 1);
    }

    #[test]
    fn a_malformed_request_gets_an_error_frame() {
        let store = Mutex::new(Store::new());
        let mut d = Duplex {
            input: io::Cursor::new(vec![0, 0, 0, 2, VERSION, 99]),
            output: vec![],
        };
        assert!(
            matches!(serve_one(&mut d, &store), Err(Error::Protocol(m)) if m.contains("unknown frame kind 99"))
        );
        let mut out = &d.output[..];
        assert!(
            matches!(read_frame(&mut out).unwrap(), Some(Frame::Error(m)) if m.contains("kind 99"))
        );
    }

    #[test]
    fn error_frames_decode_in_any_version() {
        assert_eq!(
            decode_body(&[9, KIND_ERROR, b'x']).unwrap(),
            Frame::Error("x".into())
        );
        assert!(decode_body(&[9, KIND_ACK]).is_err());
    }

    #[test]
    fn max_records_fills_exactly_one_frame() {
        let rec = RecordSummary {
            id: id(1),
            checksum: 0,
        };
        assert!(encode(&Frame::Records(vec![rec; MAX_RECORDS])).is_ok());
        assert!(encode(&Frame::Records(vec![rec; MAX_RECORDS + 1])).is_err());
    }
}
