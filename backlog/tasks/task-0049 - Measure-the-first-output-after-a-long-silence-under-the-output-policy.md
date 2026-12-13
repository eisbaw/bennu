---
id: TASK-0049
title: Measure the first output after a long silence under the output policy
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:34:58Z'
updated_date: '2026-12-13T17:48:49Z'
labels:
  - spike
  - wave-2
dependencies: []
ordinal: 49000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Gap 5, hyp G-4be7da3c and G-b200882f. With the output policy, a guest silent for T seconds pays for its whole dirty set on its next reply. Measure the hold against T and the writer rate, then test one candidate bound: background cuts while silent that ship without a release (nothing is held). Record thresholds in hyp before measuring.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 Hold for the first reply measured against silence length and dirty rate (a few points)
- [x] #2 The background-ship candidate measured against plain output; hyp assessment names the default
- [x] #3 hyp threshold and falsify-if recorded, timestamped, before the first measurement
- [x] #4 Each point records zero cuts during the silence T (supervisor log) and the measured dirty rate (pages per batch), not the configured one
- [x] #5 Bandwidth while silent is measured for the candidate; gate-check stays clean and the early-release plant still bites with background cuts on. If background-ship becomes the default, it gets a journey plus a planted 'background batch releases output' giving gate-check early-frame, in e2e
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Read onboarding; record thresholds+falsify-if in hyp; build/locate measurement path (silence T x writer rate, plain vs background-ship); run interleaved seeds; assess; file hardening.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Implementation (branch task-0049-silence): c88edf7 acceptance (early-release under output-bg), 329937b silence runs + output-bg candidate, b418a17 acceptance (default switch, journey, plant), 1ffe2ba default switch code.
Method: hyp H-b774ded2 (cost model) and H-307f6072 (candidate + decision rule) registered 17:11Z, before any run. Scenarios silence-<plain|bg>-<none|walk|set>-<T>s: 20 txns, client silent T after ack 20 (quickack: guest has nothing to send), 5 more. Writers: none; walk = remus_writer=16:10:8192 (new SPAN field: walks 32 MiB, dirty set grows ~1600 pages/s configured); set = 1024:10 (TASK-0020's 4 MiB set). output-bg = output + a background cut 1 s after the last cut with nothing held (the release is still called: the gate needs every closed epoch released; it lets nothing out).
Grid: just poc-silence 3 1 '1 4 16' on 329937b, 54/54 runs, gate oracle PASS in every one, seeds interleaved, load avg 13-31. Raw data hyp D-f4c063b2, report D-4022d3f3. First-reply hold p50 (per-run values) plain / output-bg, ms:
  none T=1: 18.4 / 19.5; T=4: 13.4 / 25.9; T=16: 28.4 / 14.3 (reply ~64-84 pages)
  walk T=1: 102 / 112; T=4: 288 / 74; T=16: 442 / 175 (plain reply 1470 / 5552 / 8388 pages; measured rate 1425, 1376 pages/s; saturates at the span)
  set T=1: 130 / 60; T=4: 62 / 134; T=16: 68 / 87 (reply ~1100 pages at every T: squash)
  Silent cuts: plain 0 in all 27 runs (AC4). output-bg: one background cut per second; silent bandwidth none 0.23-0.35 MB/s, set 4.47-4.58, walk 5.3-5.9; ~1060-1400 pages per background batch under the writers, 30-55 without.
Plant: silence-bg-none-4s-early-release 3/3 FAIL release-before-ack early-frame with 4 background cuts each.
Assessment: H-b774ded2 supported (0.85). H-307f6072 supported (0.65) by the registered rule: (a) 175 <= 0.5 x 442; (b) 0.23-0.35 <= 0.5 MB/s; (c) 4.5 <= 11.5 MB/s; (d) holds only through the min..max overlap clause: set T=4 is +72 ms p50 (the reply waits behind one in-flight 4.6 MB background batch); (e) holds. => default output-bg. Gaps G-4be7da3c, G-b200882f resolved.
Default switch (AC5): policy::DEFAULT = output-bg; poc-d-output-bg-quiet (kill after two background batches while the client is quiet; must promote a background batch; PASS) and silence-bg-none-2s-release-ahead (queue release-ahead armed during the silence, checked to fire on a background batch's release; gate FAIL early-frame) in e2e. crash-* pin output (crash-unreached would otherwise be reached by a background cut).
Gotchas: (1) the walking writer is needed: with a fixed set the dirty set saturates after one period and T does not matter. (2) A perl s||| with \| in the pattern became an empty alternation and wrote at offset 0 of poc.rs; caught by the build. (3) keep_silent must tolerate client.log not existing yet.
Rejected: skipping the release of a background epoch (the gate model needs every closed epoch released before the next block; a frame held between decision and stop would be stranded). Hardening parked: TASK-0064.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Silence runs measure the first reply after a silence T under the output policy (remus-rig silence-report, just poc-silence; guest writer gains a walking SPAN). Plain output: 0 cuts during any silence; first-reply hold p50 102/288/442 ms at T=1/4/16 s under a walking writer (1470/5552/8388 pages), flat ~60-130 ms for a fixed 4 MiB set (H-b774ded2 supported). Candidate output-bg (background cut 1 s after the last cut while nothing is held): 175 ms at walk T=16, 0.23-0.35 MB/s while an idle guest is silent, gate oracle clean in all 27 runs, early-release plant bites 3/3; costs up to one in-flight background batch on a fixed set (T=4: 134 vs 62 ms). By the pre-registered rule (H-307f6072 supported, 0.65) output-bg is the default; e2e gains poc-d-output-bg-quiet (promotes a background batch) and silence-bg-none-2s-release-ahead (planted background release, early-frame). crash-* pin output. e2e 44 checks exit 0 on 1ffe2ba. Hardening parked: TASK-0064.
<!-- SECTION:FINAL_SUMMARY:END -->
