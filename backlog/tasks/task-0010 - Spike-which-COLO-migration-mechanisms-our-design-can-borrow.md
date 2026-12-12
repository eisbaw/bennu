---
id: TASK-0010
title: 'Spike: which COLO/migration mechanisms our design can borrow'
status: To Do
assignee: []
created_date: '2026-12-12T22:35:28Z'
updated_date: '2026-12-12T23:21:09Z'
labels:
  - spike
  - wave-1
dependencies:
  - TASK-0002
  - TASK-0003
  - TASK-0004
  - TASK-0009
ordinal: 10000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Milestone 0. The project follows the PRD design; COLO is not adopted (PRD Non-goals, Decision 9). docs/prior-art.md found from code reading that COLO cannot keep the secondary paused (unconditional vm_start()). Hypothesis (in hyp, with falsification criterion committed before evidence): COLO's receiver staging (colo_cache + buffered device blob, reset -> flush RAM -> load devices) can be driven to load checkpoints into a QEMU whose vCPUs never run until promotion, with a small patch to our fork (stated diffstat bound). Also check experimentally the cut order (device save before final dirty sync). Local machine, flake QEMU, RAM-only guest. Timebox: 2 days; if exceeded, assess with what exists and stop.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 hyp hypothesis, criterion and bounds committed before any evidence commit; assessed with linked evidence at the end
- [ ] #2 Evidence that the standby's vCPUs never ran before promotion while it received at least N checkpoints
- [ ] #3 Patch diffstat recorded as evidence; PRD open decision 1 updated with which mechanisms to borrow and why
<!-- AC:END -->
