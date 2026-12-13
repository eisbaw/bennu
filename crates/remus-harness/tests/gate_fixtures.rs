//! Runs `remus-harness gate-check` on every hand-written gate evidence set
//! under `acceptance/gate/` and requires its output to equal the case's
//! `expected.verdict` byte for byte, with the matching exit code. Every
//! gate reason code must be produced by at least one case.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use remus_harness::gate::{Code, Kind};

const BIN: &str = env!("CARGO_BIN_EXE_remus-harness");

fn case_dirs() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../acceptance/gate");
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no gate cases under {}", root.display());
    dirs
}

#[test]
fn every_gate_case_gives_its_expected_verdict() {
    let mut failures = Vec::new();
    let mut codes = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for dir in case_dirs() {
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let expected = fs::read_to_string(dir.join("expected.verdict"))
            .unwrap_or_else(|e| panic!("{name}/expected.verdict: {e}"));
        let out = Command::new(BIN)
            .args(["gate-check", "--run"])
            .arg(&dir)
            .output()
            .unwrap();
        let got = String::from_utf8(out.stdout).unwrap();
        let verdict = expected
            .lines()
            .find_map(|l| l.strip_prefix("verdict "))
            .unwrap_or_else(|| panic!("{name}: no verdict line"));
        let kind = [Kind::Pass, Kind::Fail, Kind::Invalid]
            .into_iter()
            .find(|k| k.as_str() == verdict)
            .unwrap_or_else(|| panic!("{name}: unknown verdict '{verdict}'"));
        if got != expected {
            failures.push(format!("{name}:\n--- expected\n{expected}--- got\n{got}"));
        } else if out.status.code() != Some(i32::from(kind.exit_code())) {
            failures.push(format!(
                "{name}: exit {:?} for {verdict}",
                out.status.code()
            ));
        }
        kinds.insert(verdict.to_string());
        for l in expected.lines().filter_map(|l| l.strip_prefix("reason ")) {
            let code = l.split(' ').next().unwrap();
            assert!(Code::parse(code).is_some(), "{name}: unknown code {code}");
            codes.insert(code.to_string());
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let untested: Vec<&str> = Code::ALL
        .iter()
        .map(|c| c.as_str())
        .filter(|c| !codes.contains(*c))
        .collect();
    assert!(
        untested.is_empty(),
        "gate codes no case triggers: {untested:?}"
    );
    assert_eq!(
        kinds.len(),
        3,
        "cases cover PASS, FAIL and INVALID: {kinds:?}"
    );
}
