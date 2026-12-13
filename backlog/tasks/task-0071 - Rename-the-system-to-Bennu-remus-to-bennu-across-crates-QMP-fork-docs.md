---
id: TASK-0071
title: 'Rename the system to Bennu: remus-* to bennu-* across crates, QMP, fork, docs'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T19:11:22Z'
updated_date: '2026-12-13T21:55:48Z'
labels:
  - infra
  - wave-3
dependencies:
  - TASK-0065
ordinal: 71000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner decision 2026-12-13: the system is called Bennu. Mechanical rename, done between TASK-0065 and TASK-0066 rather than in the middle of a PoC: the crates (remus-rig, remus-harness, remus-guest, ...), the binaries, the QMP surface (x-remus-cut, x-remus-release, x-remus-queue, X_REMUS_OUTPUT_HELD, filter-remus), the qemu fork branch name, Justfile recipes, docs, acceptance formats and fixtures that embed names, and the qemu-patches export. Keep 'Remus' in the PRD only as the citation for where the idea comes from (the Xen paper). Acceptance formats change: an acceptance-only commit first, then a --no-ff merge (decision 11). Re-export qemu-patches/. The local directory ~/topics/remus may stay; say so in CLAUDE.md if it does.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 No remaining remus identifiers outside the PRD's citation and the git history (a grep recipe in the task notes shows it)
- [x] #2 nix develop -c just e2e passes with every journey verdict unchanged; just qemu-nix builds the renamed fork
- [x] #3 qemu-patches/ re-exported from the renamed fork branch
- [x] #4 Clean-checkout build fixed: .gitmodules no longer resolves ./qemu against the GitLab origin (which has no qemu repo). Point it at the qemu-bennu fork (../qemu-bennu.git) or an equivalent, and nix develop + just e2e work on a clean clone of bennu (shown); fork commits must be pushed before the superproject records them, stated in CLAUDE.md
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1) Fix .gitmodules to ../qemu-bennu.git, update flake/Justfile/PRD/CLAUDE.md text, verify nix develop -c just e2e on a fresh clone (gitlink still at pushed remus f0ae815). Commit. 2) Fork: create branch bennu from remus, rename series per commit (rebase with exec sed), re-export qemu-patches. 3) Superproject branch: acceptance-only rename commit, then code/docs commit (crates, binaries, QMP names, Justfile, hyp paths, gitlink), merge --no-ff. 4) Grep recipe in notes; report push commands.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Orchestrator: from TASK-0065, nix develop fails on a clean checkout because Nix resolves ./qemu against the new GitLab origin. Gate-breaking; fix it in this task.

Landed (local only, nothing pushed): a3ab854 .gitmodules url ../qemu-bennu.git + CLAUDE.md/PRD rule (fork commits on qemu-bennu before the gitlink records them); branch task-0071-bennu: 3d66975 acceptance-only rename, 5da65e6 code/docs/gitlink/qemu-patches, 10e7bbe (another agent's proposal SVGs, kept), merged --no-ff as 9ad0459; 5b2af3e CLAUDE.md note that ~/topics/remus stays. Fork: new branch bennu (8314c6f) = remus series rewritten commit by commit (path+token rename via a temp index, no squash, messages renamed); remus branch untouched at f0ae815.

Gates: e2e on a3ab854 tree: run 1 exit 1 (poc-detect supervisor died on gate QMP ECONNRESET, flaky, filed TASK-0079), run 2 exit 0 46/46 checks, 222 unit tests. Fresh clone of a3ab854 (origin repointed to GitLab, submodule fetched from qemu-bennu): nix develop -c just e2e exit 0, 46/46, 222 tests. Branch tip 5da65e6: just lint test exit 0 (checkpatch 0 errors on 10 fork commits), e2e exit 0 46/46, 19 replay verdicts identical to the pre-rename run. just qemu-nix exit 0 (qemu-bennu-11.1.4; binary has x-bennu-cut, no x-remus); built from the working tree because tracked backlog files were dirty.

PENDING OWNER PUSH (I may not push): bennu (8314c6f) is not on qemu-bennu, so a clean clone of 9ad0459+ fails to fetch the gitlink until: git -C qemu push origin bennu, then git push origin master. Recheck the fresh clone after that.

Grep recipe (expect no output from the first, two citation lines from the second, CLAUDE.md's dir note from the third):
  git grep -n -i remus -- . ':!backlog' ':!hyp' ':!PRD.md' ':!docs/prior-art.md' ':!CLAUDE.md'
  git grep -n -i remus -- PRD.md CLAUDE.md
  git grep -n -E 'crates/remus|qemu-patches/0|migration/remus' -- hyp
  git -C qemu grep -n -i remus bennu; git -C qemu log --format=%B v11.1.4..bennu | grep -ci remus   # nothing, 0
Kept on purpose: backlog/ and hyp/ records (history; one hyp scope path fixed via hyp edit), hyp/config.toml name=remus (notebook name, not a path), docs/prior-art.md (survey of the Remus paper and descendants), PRD citation, the checkout dir.
Gotchas: Nix resolves a relative submodule url against the superproject's origin; a clone from a local path therefore resolves ../qemu-bennu.git locally (repoint origin + git submodule sync first). bennu and remus have the same length, so formatting and alignment are unchanged. Comments quoting the paper's 25 ms now say 'the Xen paper'.

Orchestrator 2026-12-13: after the owner-approved pushes (qemu-bennu bennu, then bennu master), a fresh 'git clone --recurse-submodules' from GitLab fetched the fork commit master records (b7909e1, remotes/origin/bennu). The full nix develop + e2e on a fresh clone passed earlier, on a clone repointed at GitLab (implementer).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
System renamed to Bennu (crates, binaries, QMP, fork branch bennu, docs); submodule points at ../qemu-bennu.git; fresh GitLab clone fetches the fork. Journeys unchanged.
<!-- SECTION:FINAL_SUMMARY:END -->
