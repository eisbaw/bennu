//! Lint (PRD "Commit gate"): a commit that touches `acceptance/` touches
//! nothing else, so a fix cannot quietly weaken the test that caught the bug
//! in the same commit.
//!
//! `--staged` checks the index (what `git commit` without paths records);
//! `--commit REV` checks a commit against its parent; a merge commit by its
//! own changes (`git diff-tree --cc`). Renames are
//! split into delete + add, so moving a file across the boundary is mixed.
//! Run inside the work tree; needs `git`.

use std::process::{Command, ExitCode};

const ACCEPTANCE: &str = "acceptance/";

const USAGE: &str = "usage: acceptance-commit-rule (--staged | --commit REV)";

/// Paths split into (acceptance, other) when both are non-empty.
fn mixed(paths: &[String]) -> Option<(Vec<&str>, Vec<&str>)> {
    let (acc, other): (Vec<&str>, Vec<&str>) = paths
        .iter()
        .map(String::as_str)
        .partition(|p| p.starts_with(ACCEPTANCE));
    (!acc.is_empty() && !other.is_empty()).then_some((acc, other))
}

fn git_out(args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| "git printed non-UTF-8 output".to_string())
}

fn split_nul(text: &str) -> Vec<String> {
    text.split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// Paths a commit changed. For a merge, only the paths whose merged
/// content differs from every parent (`git diff-tree --cc`): the merge's
/// own edits, e.g. a conflict resolution or an "evil merge". A clean merge
/// of commits that were each checked when made changes no path of its own.
fn commit_paths(rev: &str) -> Result<Vec<String>, String> {
    let parents = git_out(&["rev-list", "--parents", "-n", "1", rev, "--"])?;
    let merge = parents.split_whitespace().count() > 2;
    let mode = if merge { "--cc" } else { "--root" };
    git_out(&[
        "diff-tree",
        "-r",
        mode,
        "--no-commit-id",
        "--name-only",
        "--no-renames",
        "-z",
        rev,
    ])
    .map(|t| split_nul(&t))
}

/// Paths the next commit records. During a merge (MERGE_HEAD present) the
/// index is judged like the merge commit it will become: as a temporary,
/// unreferenced commit object with HEAD and MERGE_HEAD as parents.
fn staged_paths() -> Result<Vec<String>, String> {
    let merge_head = git_out(&["rev-parse", "--git-path", "MERGE_HEAD"])?;
    let merge_head = merge_head.trim_end();
    let Ok(heads) = std::fs::read_to_string(merge_head) else {
        return git_out(&["diff", "--cached", "--name-only", "--no-renames", "-z"])
            .map(|t| split_nul(&t));
    };
    let tree = git_out(&["write-tree"])?;
    let mut args = vec!["commit-tree", tree.trim_end(), "-p", "HEAD"];
    for h in heads.lines().filter(|l| !l.is_empty()) {
        args.extend(["-p", h]);
    }
    args.extend(["-m", "acceptance-commit-rule: pending merge"]);
    let commit = git_out(&args)?;
    commit_paths(commit.trim_end())
}

fn changed_paths(target: &Target) -> Result<Vec<String>, String> {
    match target {
        Target::Staged => staged_paths(),
        Target::Commit(rev) => commit_paths(rev),
    }
}

enum Target {
    Staged,
    Commit(String),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (target, what) = match &args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--staged"] => (Target::Staged, "staged changes".to_string()),
        ["--commit", rev] => (Target::Commit(rev.to_string()), format!("commit {rev}")),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(64);
        }
    };
    let paths = match changed_paths(&target) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("acceptance-commit-rule: {what}: {e}");
            return ExitCode::from(2);
        }
    };
    match mixed(&paths) {
        None => {
            println!("acceptance-commit-rule: {what}: ok");
            ExitCode::SUCCESS
        }
        Some((acc, other)) => {
            eprintln!(
                "acceptance-commit-rule: {what} mixes acceptance/ with other paths; \
                 commit acceptance/ changes on their own.\n  acceptance: {}\n  other: {}",
                acc.join(" "),
                other.join(" ")
            );
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_a_mix_is_a_violation() {
        assert_eq!(mixed(&p(&[])), None);
        assert_eq!(mixed(&p(&["acceptance/a", "acceptance/b/c"])), None);
        assert_eq!(mixed(&p(&["src/a", "Justfile"])), None);
        assert_eq!(
            mixed(&p(&["acceptance/a", "src/b"])),
            Some((vec!["acceptance/a"], vec!["src/b"]))
        );
        // Prefix match is on the directory, not the word.
        assert_eq!(mixed(&p(&["acceptance-notes.md", "src/b"])), None);
        assert_eq!(mixed(&p(&["crates/x/acceptance/a", "src/b"])), None);
    }
}
