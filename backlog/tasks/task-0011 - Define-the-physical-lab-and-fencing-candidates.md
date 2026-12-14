---
id: TASK-0011
title: Define the physical lab and fencing candidates
status: To Do
assignee: []
created_date: '2026-12-12T22:35:29Z'
updated_date: '2026-12-14T22:21:01Z'
labels:
  - research
  - needs-human
  - wave-2
  - mvp
dependencies: []
priority: high
ordinal: 11000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Milestone 0b needs hardware that is not yet defined. List what the lab needs (two data hosts with remote power control, witness, client host, controllable switch, support for the pinned -cpu model), what exists today, and the fencing options each allows (switch-port/SDN cut, BMC power-off, lease self-fencing). Needs the owner's input. 'No lab available' is a valid outcome.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Lab requirements in PRD 'Two rigs'; concrete inventory in lab/ (not the PRD)
- [ ] #2 Fencing candidates listed with the mechanism enforcing single authority for traffic and for storage
- [ ] #3 Owner has confirmed the inventory, or confirmed that no lab is available yet
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Deferred by owner (2026-12-12): lab hardware waits until two local QEMUs fail over correctly on the namespace rig (TASK-0019). PRD Decision 10.

Orchestrator 2026-12-13: unparked for wave 2. The owner's condition was 'two local QEMUs work', and they do (PoC-A through D). This runs in parallel with the wave-2 local work; it needs owner input on hardware.

Fable backlog refinement 2026-12-14: high. Blocks the two-host run (TASK-0140) and the fence choice (TASK-0012); needs the owner's hardware answer, nothing else. 'No lab' keeps every lab task parked and the MVP on the rig.
<!-- SECTION:NOTES:END -->
