//! Lint (PRD "Commit gate"): a commit that touches `acceptance/` touches
//! nothing else, so a fix cannot quietly weaken the test that caught the bug
//! in the same commit.
//!
//! `--staged` checks the index (what `git commit` without paths records);
//! `--commit REV` checks a commit against its parent; a merge commit by its
//! own edits (`git diff-tree --cc`) and by each non-merge commit it brings
//! in (`REV^1..REV`). Renames are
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

/// One set of paths to judge, named for the report.
type Change = (String, Vec<String>);

fn is_merge(rev: &str) -> Result<bool, String> {
    let parents = git_out(&["rev-list", "--parents", "-n", "1", rev, "--"])?;
    Ok(parents.split_whitespace().count() > 2)
}

/// Paths a commit itself changed: against its parent (or the empty tree)
/// for a plain commit; for a merge, the paths whose merged content differs
/// from every parent (`git diff-tree --cc`), i.e. the merge's own edits,
/// such as an "evil merge".
fn own_paths(rev: &str) -> Result<Vec<String>, String> {
    let mode = if is_merge(rev)? { "--cc" } else { "--root" };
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

/// What a commit brings, as changes to judge. A plain commit is one change.
/// A merge is its own edits plus every commit it brings in (`rev^1..rev`),
/// each judged by its own paths, merges among them included: a clean merge
/// must not launder a branch commit, or a nested merge, that mixed paths.
fn commit_changes(rev: &str, label: &str) -> Result<Vec<Change>, String> {
    if !is_merge(rev)? {
        return Ok(vec![(label.to_string(), own_paths(rev)?)]);
    }
    let mut changes = vec![(format!("{label} (merge's own edits)"), own_paths(rev)?)];
    let this = git_out(&["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?;
    let range = format!("{rev}^1..{rev}");
    for c in git_out(&["rev-list", &range, "--"])?.lines() {
        if c == this.trim_end() {
            continue;
        }
        let short = &c[..c.len().min(12)];
        changes.push((format!("{label}: merged commit {short}"), own_paths(c)?));
    }
    Ok(changes)
}

/// What the next commit records. During a merge (MERGE_HEAD present) the
/// index is judged like the merge commit it will become, via a temporary,
/// unreferenced commit object with HEAD and MERGE_HEAD as parents; its
/// merged range is HEAD..MERGE_HEAD.
fn staged_changes(label: &str) -> Result<Vec<Change>, String> {
    let merge_head = git_out(&["rev-parse", "--git-path", "MERGE_HEAD"])?;
    let merge_head = merge_head.trim_end();
    let Ok(heads) = std::fs::read_to_string(merge_head) else {
        let staged = git_out(&["diff", "--cached", "--name-only", "--no-renames", "-z"])?;
        return Ok(vec![(label.to_string(), split_nul(&staged))]);
    };
    let tree = git_out(&["write-tree"])?;
    let mut args = vec!["commit-tree", tree.trim_end(), "-p", "HEAD"];
    for h in heads.lines().filter(|l| !l.is_empty()) {
        args.extend(["-p", h]);
    }
    args.extend(["-m", "acceptance-commit-rule: pending merge"]);
    let commit = git_out(&args)?;
    commit_changes(commit.trim_end(), &format!("{label} (pending merge)"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (label, changes) = match &args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--staged"] => (
            "staged changes".to_string(),
            staged_changes("staged changes"),
        ),
        ["--commit", rev] => {
            let label = format!("commit {rev}");
            let changes = commit_changes(rev, &label);
            (label, changes)
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(64);
        }
    };
    let changes = match changes {
        Ok(c) => c,
        Err(e) => {
            eprintln!("acceptance-commit-rule: {label}: {e}");
            return ExitCode::from(2);
        }
    };
    let mut ok = true;
    for (what, paths) in &changes {
        if let Some((acc, other)) = mixed(paths) {
            ok = false;
            eprintln!(
                "acceptance-commit-rule: {what} mixes acceptance/ with other paths; \
                 commit acceptance/ changes on their own.\n  acceptance: {}\n  other: {}",
                acc.join(" "),
                other.join(" ")
            );
        }
    }
    if !ok {
        return ExitCode::from(1);
    }
    println!("acceptance-commit-rule: {label}: ok");
    ExitCode::SUCCESS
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
