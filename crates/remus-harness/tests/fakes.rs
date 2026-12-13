//! The checker against live fake servers on loopback (TESTING.md "Prove the
//! check bites"). No QEMU and no rig: this test plays the rig. It waits for
//! K acknowledgements in the client log, "kills the primary" by switching
//! the fake into its failover behaviour, writes the rig log a real rig would
//! write for that run, queries the fake as the promoted node and runs the
//! checker binary.
//!
//! The fakes reuse the real server code from `remus-wire`; the honest fake
//! *is* that server. Expected verdicts and reason codes live in
//! `acceptance/fakes.expected`; the specific details (which ID went
//! missing) are asserted here because they depend on run timing.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use remus_harness::client_log::ClientLog;
use remus_harness::guest_frames::{FrameKind, GuestFrame, GuestFrames};
use remus_harness::manifest::Manifest;
use remus_harness::rig_log::{self, RigEvent};
use remus_harness::text::now_ns;
use remus_harness::verdict::{Code, Kind, Verdict};
use remus_wire::{Frame, RecordSummary, Store, TxnId};

const BIN: &str = env!("CARGO_BIN_EXE_remus-harness");
/// Low-entropy fixture nonces: this run's, and a "previous run's".
const NONCE: u64 = 0x0000_0000_c0ff_ee01;
const STALE_NONCE: u64 = 0x0000_0000_c0ff_ee00;
const K: u64 = 3;
const COUNT: u64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fake {
    /// The real server; failover changes nothing (a perfect standby).
    Honest,
    /// Loses the newest stored record at failover.
    Lossy,
    /// Resets the client's connection on its first request after failover.
    Resetting,
    /// At failover, holds the same sequence numbers under an earlier run's
    /// nonce instead of this run's (a guest left over from a previous run).
    Stale,
    /// After failover, stores each TXN but ACKs it with a wrong seq.
    MisackSeq,
    /// After failover, stores each TXN but ACKs it with a wrong checksum.
    MisackChecksum,
}

const FAKES: [(&str, Fake); 6] = [
    ("honest", Fake::Honest),
    ("lossy", Fake::Lossy),
    ("resetting", Fake::Resetting),
    ("stale", Fake::Stale),
    ("misack-seq", Fake::MisackSeq),
    ("misack-checksum", Fake::MisackChecksum),
];

struct FakeServer {
    addr: SocketAddr,
    store: Arc<Mutex<Store>>,
    failed_over: Arc<AtomicBool>,
}

impl FakeServer {
    fn start(kind: Fake) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let store = Arc::new(Mutex::new(Store::new()));
        let failed_over = Arc::new(AtomicBool::new(false));
        let (s, f) = (Arc::clone(&store), Arc::clone(&failed_over));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let opened_before_failover = !f.load(Ordering::SeqCst);
                let (s, f) = (Arc::clone(&s), Arc::clone(&f));
                std::thread::spawn(move || serve(kind, stream, &s, &f, opened_before_failover));
            }
        });
        FakeServer {
            addr,
            store,
            failed_over,
        }
    }

    /// Apply the fake's failover behaviour; returns the IDs it lost.
    fn fail_over(&self, kind: Fake) -> Vec<TxnId> {
        let mut store = self.store.lock().unwrap();
        let lost = match kind {
            Fake::Honest | Fake::Resetting | Fake::MisackSeq | Fake::MisackChecksum => vec![],
            Fake::Lossy => vec![store.pop_last().expect("records before failover").id],
            Fake::Stale => {
                let mut stale = Store::new();
                for r in store.records() {
                    let id = TxnId {
                        nonce: STALE_NONCE,
                        seq: r.id.seq,
                    };
                    stale.insert(id, r.payload.clone()).unwrap();
                }
                let lost = store.records().iter().map(|r| r.id).collect();
                *store = stale;
                lost
            }
        };
        self.failed_over.store(true, Ordering::SeqCst);
        lost
    }
}

fn serve(
    kind: Fake,
    mut stream: TcpStream,
    store: &Mutex<Store>,
    failed_over: &AtomicBool,
    old: bool,
) {
    loop {
        if kind == Fake::Resetting && old {
            // Wait for the next request; after failover, close with it
            // unread, which makes the kernel send RST.
            match stream.peek(&mut [0u8; 1]) {
                Ok(0) | Err(_) => return,
                Ok(_) if failed_over.load(Ordering::SeqCst) => return,
                Ok(_) => {}
            }
        }
        let misack = matches!(kind, Fake::MisackSeq | Fake::MisackChecksum);
        if misack && old && failed_over.load(Ordering::SeqCst) {
            if !misack_one(kind, &mut stream, store) {
                return;
            }
            continue;
        }
        match remus_wire::serve_one(&mut stream, store) {
            Ok(true) => {}
            Ok(false) | Err(_) => return,
        }
    }
}

/// Store one TXN like the real server, then ACK it with one field wrong.
/// Returns false when the connection is done.
fn misack_one(kind: Fake, stream: &mut TcpStream, store: &Mutex<Store>) -> bool {
    let Ok(Some(Frame::Txn {
        id,
        checksum,
        payload,
    })) = remus_wire::read_frame(stream)
    else {
        return false;
    };
    store.lock().unwrap().insert(id, payload).unwrap();
    let (id, checksum) = match kind {
        Fake::MisackSeq => (
            TxnId {
                seq: id.seq + 1,
                ..id
            },
            checksum,
        ),
        _ => (id, checksum ^ 1),
    };
    remus_wire::write_frame(stream, &Frame::Ack(RecordSummary { id, checksum })).is_ok()
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "fakes-{name}-{}-{}",
        std::process::id(),
        now_ns()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn ack_count(log: &Path) -> u64 {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.split(' ').nth(1) == Some("ack"))
        .count() as u64
}

struct Outcome {
    verdict: Verdict,
    exit: i32,
    lost: Vec<TxnId>,
    acked: Vec<u64>,
}

/// One simulated failover run against a fake.
fn run(name: &str, kind: Fake) -> Outcome {
    let dir = scratch(name);
    let fake = FakeServer::start(kind);
    let manifest = Manifest {
        nonce: NONCE,
        min_acks_before_kill: K,
        primary: "primary".into(),
        standbys: vec!["standby".into()],
        links: vec![
            ("primary-up".into(), "primary".into()),
            ("standby-up".into(), "standby".into()),
        ],
        crash_point: None,
        expect: None,
    };
    fs::write(dir.join("manifest"), manifest.render()).unwrap();
    fs::write(dir.join("rig.log"), rig_log::header()).unwrap();
    let client_log = dir.join("client.log");
    let mut client = Command::new(BIN)
        .args([
            "client",
            "--server",
            &fake.addr.to_string(),
            "--nonce",
            "00000000c0ffee01",
        ])
        .args([
            "--count",
            &COUNT.to_string(),
            "--interval-ms",
            "30",
            "--reply-timeout-ms",
            "3000",
        ])
        .arg("--log")
        .arg(&client_log)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // Event-triggered kill: after the K-th acknowledgement, not after a delay.
    let deadline = Instant::now() + Duration::from_secs(20);
    while ack_count(&client_log) < K {
        assert!(
            Instant::now() < deadline,
            "no {K} acks: {:?}",
            fs::read_to_string(&client_log)
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    // Links are cut before the SIGKILL, as the rig does.
    let mut rig = fs::OpenOptions::new()
        .append(true)
        .open(dir.join("rig.log"))
        .unwrap();
    let mut log_event = |e: RigEvent| rig.write_all(e.line().as_bytes()).unwrap();
    log_event(RigEvent::LinkDown {
        t: now_ns(),
        link: "primary-up".into(),
        after_ack: None,
    });
    let kill_t = now_ns();
    let lost = fake.fail_over(kind);
    log_event(RigEvent::Kill {
        t: kill_t,
        node: "primary".into(),
        after_ack: Some(K),
    });
    log_event(RigEvent::Dead {
        t: now_ns(),
        node: "primary".into(),
    });
    log_event(RigEvent::Promoted {
        t: now_ns(),
        node: "standby".into(),
        seen: None,
    });

    let status = client.wait().unwrap();
    let log = ClientLog::parse(&fs::read_to_string(&client_log).unwrap(), "client.log").unwrap();
    assert_eq!(status.success(), log.end().unwrap().1.as_str() == "done");

    let q = Command::new(BIN)
        .args([
            "query",
            "--server",
            &fake.addr.to_string(),
            "--node",
            "standby",
            "--out",
        ])
        .arg(dir.join("query"))
        .status()
        .unwrap();
    assert!(q.success(), "query failed, see {}", dir.display());

    // A real rig writes these from the switch capture, after the query.
    // On loopback the "standby" is the fake itself and nothing else emits:
    // each reply after the kill is a standby frame at its ack's time.
    let frames = GuestFrames {
        until: now_ns(),
        captured: vec![
            ("primary-up".into(), "primary".into()),
            ("standby-up".into(), "standby".into()),
        ],
        frames: log
            .acks()
            .filter(|a| a.0 > kill_t)
            .map(|a| GuestFrame {
                t: a.0,
                link: "standby-up".into(),
                kind: FrameKind::Reply,
            })
            .collect(),
    };
    fs::write(dir.join("guest-frames"), frames.render()).unwrap();

    let out = Command::new(BIN)
        .arg("check")
        .arg("--client-log")
        .arg(&client_log)
        .arg("--manifest")
        .arg(dir.join("manifest"))
        .arg("--rig-log")
        .arg(dir.join("rig.log"))
        .arg("--query")
        .arg(dir.join("query"))
        .arg("--guest-frames")
        .arg(dir.join("guest-frames"))
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    fs::write(dir.join("verdict"), &text).unwrap();
    Outcome {
        verdict: Verdict::parse(&text, "verdict").unwrap_or_else(|e| panic!("{e}: {text}")),
        exit: out.status.code().unwrap(),
        lost,
        acked: log.acks().map(|a| a.1).collect(),
    }
}

/// `acceptance/fakes.expected`: `<fake> <VERDICT> [<reason-code>...]`.
fn expectations() -> BTreeMap<String, (String, BTreeSet<String>)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../acceptance/fakes.expected");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut w = l.split(' ');
            let name = w.next().unwrap().to_string();
            let kind = w
                .next()
                .unwrap_or_else(|| panic!("no verdict: {l}"))
                .to_string();
            (name, (kind, w.map(str::to_string).collect()))
        })
        .collect()
}

fn assert_expected(name: &str, o: &Outcome) {
    let (kind, codes) = &expectations()[name];
    assert_eq!(
        o.verdict.kind().as_str(),
        kind,
        "{name}: {}",
        o.verdict.render()
    );
    assert_eq!(o.exit, o.verdict.kind().exit_code());
    let got: BTreeSet<String> = o
        .verdict
        .reasons()
        .iter()
        .map(|r| r.code.as_str().to_string())
        .collect();
    assert_eq!(&got, codes, "{name}: {}", o.verdict.render());
    assert!(o.verdict.acks_before_kill >= K);
}

#[test]
fn every_fake_has_an_expectation() {
    let names: BTreeSet<String> = FAKES.iter().map(|(n, _)| n.to_string()).collect();
    let listed: BTreeSet<String> = expectations().into_keys().collect();
    assert_eq!(names, listed);
}

#[test]
fn honest_fake_passes_with_latency() {
    let o = run("honest", Fake::Honest);
    assert_expected("honest", &o);
    assert_eq!(o.verdict.kind(), Kind::Pass);
    assert_eq!(o.acked.len() as u64, COUNT);
    assert!(o.verdict.failover_latency_ns.is_some());
}

#[test]
fn lossy_fake_fails_naming_the_lost_id() {
    let o = run("lossy", Fake::Lossy);
    assert_expected("lossy", &o);
    let [lost] = o.lost[..] else {
        panic!("{:?}", o.lost)
    };
    assert!(
        o.acked.contains(&lost.seq),
        "the lost record was acknowledged"
    );
    let missing: Vec<&str> = o
        .verdict
        .reasons()
        .iter()
        .filter(|r| r.code == Code::MissingId)
        .map(|r| r.detail.as_str())
        .collect();
    assert_eq!(missing, [lost.to_string()]);
}

#[test]
fn resetting_fake_fails_naming_the_reset() {
    let o = run("resetting", Fake::Resetting);
    assert_expected("resetting", &o);
    let r = &o.verdict.reasons()[0];
    assert_eq!(r.code, Code::ConnectionReset);
    assert!(r.detail.contains("reset"), "{}", r.detail);
}

#[test]
fn previous_run_ids_are_not_counted_as_present() {
    let o = run("stale", Fake::Stale);
    assert_expected("stale", &o);
    let missing: BTreeSet<String> = o
        .verdict
        .reasons()
        .iter()
        .filter(|r| r.code == Code::MissingId)
        .map(|r| r.detail.clone())
        .collect();
    let lost: BTreeSet<String> = o.lost.iter().map(TxnId::to_string).collect();
    assert!(lost.len() as u64 >= K);
    assert_eq!(missing, lost);
}

#[test]
fn a_mismatched_ack_seq_ends_the_run_as_a_protocol_error() {
    let o = run("misack-seq", Fake::MisackSeq);
    assert_expected("misack-seq", &o);
    assert!(o.verdict.reasons()[0].detail.contains("does not match TXN"));
}

#[test]
fn a_mismatched_ack_checksum_ends_the_run_as_a_protocol_error() {
    let o = run("misack-checksum", Fake::MisackChecksum);
    assert_expected("misack-checksum", &o);
    assert!(o.verdict.reasons()[0].detail.contains("does not match TXN"));
}
