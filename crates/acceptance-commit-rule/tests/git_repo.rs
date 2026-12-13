//! The rule against real git repositories: it must reject a mixed commit and
//! a mixed staged set, and accept pure ones. Each test makes a throwaway
//! repository under cargo's target tmpdir, isolated from user git config.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const BIN: &str = env!("CARGO_BIN_EXE_acceptance-commit-rule");

fn fresh_repo(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("commit-rule-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    dir
}

/// Git with no user/system config (no hooks, signing or templates leak
/// in) and a fixed identity for the throwaway repository.
fn git_cmd(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid");
    c
}

fn git(dir: &Path, args: &[&str]) {
    let out = git_cmd(dir).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write(dir: &Path, path: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    std::fs::write(&p, format!("{old}x\n")).unwrap();
}

fn commit(dir: &Path, paths: &[&str]) {
    for p in paths {
        write(dir, p);
    }
    git(dir, &[&["add", "--"][..], paths].concat());
    git(dir, &["commit", "-q", "-m", "fixture"]);
}

fn rule(dir: &Path, args: &[&str]) -> Output {
    // The rule runs git itself: give it the same isolation.
    Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
}

fn assert_ok(out: &Output) {
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn assert_mixed(out: &Output, acceptance: &str, other: &str) {
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr: {err}");
    assert!(err.contains("mixes acceptance/ with other paths"), "{err}");
    assert!(err.contains(&format!("acceptance: {acceptance}")), "{err}");
    assert!(err.contains(&format!("other: {other}")), "{err}");
}

#[test]
fn rejects_a_mixed_commit_and_accepts_pure_ones() {
    let dir = fresh_repo("commits");
    commit(&dir, &["src/a.rs"]);
    assert_ok(&rule(&dir, &["--commit", "HEAD"]));
    commit(&dir, &["acceptance/fixture"]);
    assert_ok(&rule(&dir, &["--commit", "HEAD"]));
    commit(&dir, &["acceptance/fixture", "src/a.rs"]);
    assert_mixed(
        &rule(&dir, &["--commit", "HEAD"]),
        "acceptance/fixture",
        "src/a.rs",
    );
    // Earlier commits are still judged on their own.
    assert_ok(&rule(&dir, &["--commit", "HEAD~1"]));
}

#[test]
fn rejects_a_mixed_root_commit() {
    let dir = fresh_repo("root");
    commit(&dir, &["acceptance/x", "Justfile"]);
    assert_mixed(
        &rule(&dir, &["--commit", "HEAD"]),
        "acceptance/x",
        "Justfile",
    );
}

#[test]
fn rejects_a_rename_across_the_boundary() {
    let dir = fresh_repo("rename");
    commit(&dir, &["acceptance/x"]);
    git(&dir, &["mv", "acceptance/x", "x"]);
    git(&dir, &["commit", "-q", "-m", "move"]);
    assert_mixed(&rule(&dir, &["--commit", "HEAD"]), "acceptance/x", "x");
}

#[test]
fn rejects_a_mixed_staged_set() {
    let dir = fresh_repo("staged");
    commit(&dir, &["src/a.rs"]);
    assert_ok(&rule(&dir, &["--staged"]));
    write(&dir, "acceptance/new");
    git(&dir, &["add", "acceptance/new"]);
    assert_ok(&rule(&dir, &["--staged"]));
    write(&dir, "src/a.rs");
    git(&dir, &["add", "src/a.rs"]);
    assert_mixed(&rule(&dir, &["--staged"]), "acceptance/new", "src/a.rs");
}

#[test]
fn a_git_error_is_not_a_pass() {
    let dir = fresh_repo("nohead");
    let out = rule(&dir, &["--commit", "HEAD"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rule(&dir, &[]).status.code(), Some(64));
}

#[test]
fn a_merge_of_separate_commits_is_not_judged_as_one() {
    let dir = fresh_repo("merge");
    commit(&dir, &["src/a.rs"]);
    git(&dir, &["checkout", "-q", "-b", "side"]);
    commit(&dir, &["acceptance/x"]);
    commit(&dir, &["src/b.rs"]);
    git(&dir, &["checkout", "-q", "-"]);
    commit(&dir, &["src/c.rs"]);
    git(&dir, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    let out = rule(&dir, &["--commit", "HEAD"]);
    assert_ok(&out);
    assert!(String::from_utf8_lossy(&out.stdout).contains("merge commit, not checked"));
    // The branch commits themselves are each pure.
    assert_ok(&rule(&dir, &["--commit", "HEAD^2~1"]));
    assert_ok(&rule(&dir, &["--commit", "HEAD^2"]));
}
