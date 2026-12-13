//! Runs the checker binary on every hand-written evidence set under
//! `acceptance/fixtures/` and requires its output to equal the fixture's
//! `expected.verdict` byte for byte (verdict, every reason with its detail,
//! and the numbers). Paths are passed relative to the fixture directory, so
//! file names in `bad-evidence` details are stable.
//!
//! Every reason code must be produced by at least one fixture: a code no
//! fixture triggers is a check never shown to bite.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use remus_harness::verdict::{Code, Kind, Verdict};

const BIN: &str = env!("CARGO_BIN_EXE_remus-harness");

fn fixture_dirs() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../acceptance/fixtures");
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no fixtures under {}", root.display());
    dirs
}

fn run_check(dir: &Path) -> (String, i32) {
    let mut cmd = Command::new(BIN);
    cmd.current_dir(dir).args([
        "check",
        "--client-log",
        "client.log",
        "--manifest",
        "manifest",
        "--rig-log",
        "rig.log",
    ]);
    if dir.join("query").exists() {
        cmd.args(["--query", "query"]);
    }
    let out = cmd.output().unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        out.status.code().unwrap(),
    )
}

#[test]
fn every_fixture_gives_its_expected_verdict() {
    let mut failures = Vec::new();
    let mut codes = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for dir in fixture_dirs() {
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let expected_path = dir.join("expected.verdict");
        let expected = fs::read_to_string(&expected_path)
            .unwrap_or_else(|e| panic!("{}: {e}", expected_path.display()));
        let parsed = Verdict::parse(&expected, &name).unwrap_or_else(|e| panic!("{e}"));
        let (got, exit) = run_check(&dir);
        if got != expected {
            failures.push(format!("{name}:\n--- expected\n{expected}--- got\n{got}"));
        } else if exit != parsed.kind().exit_code() {
            failures.push(format!("{name}: exit {exit} for {}", parsed.kind()));
        }
        kinds.insert(parsed.kind().as_str());
        codes.extend(parsed.reasons().iter().map(|r| r.code.as_str()));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let all: BTreeSet<&str> = Code::ALL.iter().map(|c| c.as_str()).collect();
    let untested: Vec<&&str> = all.difference(&codes).collect();
    assert!(
        untested.is_empty(),
        "reason codes no fixture triggers: {untested:?}"
    );
    let all_kinds: BTreeSet<&str> = [Kind::Pass, Kind::Fail, Kind::Invalid]
        .iter()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(kinds, all_kinds);
}
