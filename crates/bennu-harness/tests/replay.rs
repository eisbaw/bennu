//! `bennu-harness replay --run DIR`: a run directory is re-judged from its
//! own files and must give the recorded verdict byte for byte. Built from
//! the unprotected fixture, the evidence shape of the negative-control
//! journey (crates/bennu-rig `unprotected` scenario).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_bennu-harness");

/// A fresh run directory holding the fixture's evidence and its expected
/// verdict as the recorded `verdict`, as the rig writes one.
fn run_dir(name: &str) -> PathBuf {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../acceptance/fixtures/unprotected-no-promoted-node");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("replay-{name}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for f in ["client.log", "manifest", "rig.log"] {
        fs::copy(fixture.join(f), dir.join(f)).unwrap();
    }
    fs::copy(fixture.join("expected.verdict"), dir.join("verdict")).unwrap();
    dir
}

/// Replay `dir` from an unrelated working directory: nothing but the
/// directory itself may be needed.
fn replay(dir: &Path) -> (String, i32) {
    let out = Command::new(BIN)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .args(["replay", "--run"])
        .arg(dir)
        .output()
        .unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        out.status.code().unwrap(),
    )
}

#[test]
fn replay_reproduces_the_recorded_verdict() {
    let dir = run_dir("same");
    let (out, code) = replay(&dir);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("replay reproduced "), "{out}");
    assert!(out.contains("verdict FAIL\nreason reply-timeout "), "{out}");
    assert!(out.contains("\nreason no-promoted-node\n"), "{out}");
}

#[test]
fn check_run_matches_check_with_paths() {
    let dir = run_dir("check");
    let by_dir = Command::new(BIN)
        .args(["check", "--run"])
        .arg(&dir)
        .output()
        .unwrap();
    let by_paths = Command::new(BIN)
        .current_dir(&dir)
        .args([
            "check",
            "--client-log",
            "client.log",
            "--manifest",
            "manifest",
            "--rig-log",
            "rig.log",
        ])
        .output()
        .unwrap();
    assert_eq!(by_dir.stdout, by_paths.stdout);
    assert_eq!(by_dir.status.code(), Some(1));
    assert_eq!(by_paths.status.code(), Some(1));
}

#[test]
fn replay_names_a_weakened_recorded_verdict() {
    let dir = run_dir("weakened");
    let v = fs::read_to_string(dir.join("verdict")).unwrap();
    fs::write(
        dir.join("verdict"),
        v.replace("reason no-promoted-node\n", ""),
    )
    .unwrap();
    let (out, code) = replay(&dir);
    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with("replay differs "), "{out}");
    let replayed = out.split("--- replayed\n").nth(1).unwrap();
    assert!(replayed.contains("reason no-promoted-node\n"), "{out}");
}

#[test]
fn replay_judges_the_evidence_not_the_recorded_verdict() {
    // A no-op kill: the rig log lost its kill. Re-judged, the run proves
    // nothing (INVALID no-kill), which differs from the recorded FAIL.
    let dir = run_dir("evidence");
    let rig = fs::read_to_string(dir.join("rig.log")).unwrap();
    let no_kill: String = rig
        .lines()
        .filter(|l| !l.contains(" kill primary"))
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(dir.join("rig.log"), no_kill).unwrap();
    let (out, code) = replay(&dir);
    assert_eq!(code, 1, "{out}");
    let replayed = out.split("--- replayed\n").nth(1).unwrap();
    assert!(replayed.contains("verdict INVALID\n"), "{out}");
    assert!(replayed.contains("reason no-kill"), "{out}");
}

#[test]
fn replay_without_a_recorded_verdict_is_a_harness_error() {
    let dir = run_dir("unrecorded");
    fs::rename(dir.join("verdict"), dir.join("verdict.moved")).unwrap();
    let (out, code) = replay(&dir);
    assert_eq!(code, 70, "{out}");
}

#[test]
fn a_missing_run_directory_is_a_harness_error_naming_it() {
    for cmd in ["check", "replay"] {
        let out = Command::new(BIN)
            .args([cmd, "--run", "/nonexistent/run"])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(70), "{cmd}: {err}");
        assert!(
            err.contains("/nonexistent/run: not a directory"),
            "{cmd}: {err}"
        );
    }
}
