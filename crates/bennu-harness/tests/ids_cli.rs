//! `bennu-harness ids` exit codes and output, on hand-written evidence: a
//! check that has never failed has not been shown to work (TESTING.md).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_bennu-harness");
const NONCE: &str = "00000000c0ffee01";

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "ids-{name}-{}-{}",
        std::process::id(),
        bennu_harness::text::now_ns()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Client log acknowledging seqs 1..=n, checksum 0x100 + seq.
fn client_log(n: u64) -> String {
    let mut s = format!(
        "bennu-client-log 2\nclock realtime\nnonce {NONCE}\nserver 10.0.0.100:7000\n\
         count {n}\npayload-bytes 8\ninterval-ns 0\nreply-timeout-ns 1000\n1 connect\n"
    );
    for seq in 1..=n {
        let c = format!("{:08x}", 0x100 + seq);
        s.push_str(&format!(
            "{} send {seq} {c}\n{} ack {seq} {c}\n",
            2 * seq,
            2 * seq + 1
        ));
    }
    s.push_str(&format!("{} end done\n", 2 * n + 2));
    s
}

fn query(seqs: &[u64]) -> String {
    let mut s = "bennu-query 2\nclock realtime\nnode primary\nstart 5\n".to_string();
    for seq in seqs {
        s.push_str(&format!("record {NONCE} {seq} {:08x}\n", 0x100 + seq));
    }
    s.push_str(&format!("end {}\ndone 6\n", seqs.len()));
    s
}

fn ids(name: &str, client: &str, query: &str) -> (Option<i32>, String) {
    let d = scratch(name);
    fs::write(d.join("client.log"), client).unwrap();
    fs::write(d.join("query"), query).unwrap();
    let out = Command::new(BIN)
        .arg("ids")
        .arg("--client-log")
        .arg(d.join("client.log"))
        .arg("--query")
        .arg(d.join("query"))
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn exact_match_exits_zero() {
    let r = ids("match", &client_log(3), &query(&[1, 2, 3]));
    assert_eq!(r, (Some(0), format!("ids-match {NONCE} 3\n")));
}

#[test]
fn a_dropped_id_is_named() {
    let r = ids("dropped", &client_log(3), &query(&[1, 3]));
    assert_eq!(r, (Some(1), format!("missing-id {NONCE}:2\n")));
}

#[test]
fn an_extra_id_is_named() {
    let r = ids("extra", &client_log(2), &query(&[1, 2, 3]));
    assert_eq!(r, (Some(1), format!("unacknowledged-id {NONCE}:3\n")));
}

#[test]
fn no_acks_proves_nothing() {
    let (code, out) = ids("no-acks", &client_log(0), &query(&[]));
    assert_eq!(code, Some(2), "{out}");
    assert!(out.starts_with("no-acks "), "{out}");
}

#[test]
fn a_failed_query_fails() {
    let q = "bennu-query 2\nclock realtime\nnode primary\nstart 5\nerror connect refused\ndone 6\n";
    let (code, out) = ids("query-failed", &client_log(1), q);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.starts_with("query-failed connect refused"), "{out}");
}

#[test]
fn unreadable_evidence_proves_nothing() {
    let (code, out) = ids("bad", "garbage\n", &query(&[]));
    assert_eq!(code, Some(2), "{out}");
    assert!(out.starts_with("bad-evidence "), "{out}");
}

#[test]
fn a_run_that_did_not_end_done_proves_nothing() {
    let timed_out = client_log(2).replace("end done", "end timeout");
    let (code, out) = ids("timeout", &timed_out, &query(&[1, 2]));
    assert_eq!(code, Some(2), "{out}");
    assert_eq!(out, "client-not-done the client log has end timeout\n");
    let truncated = client_log(2).replace("6 end done\n", "");
    let (code, out) = ids("truncated", &truncated, &query(&[1, 2]));
    assert_eq!(code, Some(2), "{out}");
    assert_eq!(out, "client-not-done the client log has no end line\n");
}
