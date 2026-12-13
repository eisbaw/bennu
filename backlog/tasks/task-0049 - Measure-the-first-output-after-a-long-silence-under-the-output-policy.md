---
id: TASK-0049
title: Measure the first output after a long silence under the output policy
status: To Do
assignee: []
created_date: '2026-12-13T12:34:58Z'
updated_date: '2026-12-13T12:39:27Z'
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
- [ ] #1 Hold for the first reply measured against silence length and dirty rate (a few points)
- [ ] #2 The background-ship candidate measured against plain output; hyp assessment names the default
- [ ] #3 hyp threshold and falsify-if recorded, timestamped, before the first measurement
- [ ] #4 Each point records zero cuts during the silence T (supervisor log) and the measured dirty rate (pages per batch), not the configured one
- [ ] #5 Bandwidth while silent is measured for the candidate; gate-check stays clean and the early-release plant still bites with background cuts on. If background-ship becomes the default, it gets a journey plus a planted 'background batch releases output' giving gate-check early-frame, in e2e
<!-- AC:END -->
