---
id: TASK-0062
title: 'filter-remus: held packets keep a raw sender pointer across NIC unplug'
status: To Do
assignee: []
created_date: '2026-12-13T16:09:13Z'
updated_date: '2026-12-14T22:20:49Z'
labels:
  - hardening
  - wave-2
  - parked
dependencies: []
priority: low
ordinal: 62000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
filter-remus (TASK-0050) stores NetClientState *sender per held packet. A NIC hot-unplug while packets are held would leave dangling pointers that the next x-remus-release dereferences (filter-buffer purges by sender on cleanup; filter-remus does not). Out of PoC scope (no hotplug); fix by purging a deleted sender's packets with an error, or refusing unplug while held.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A test hot-unplugs the NIC with packets held and QEMU neither crashes nor sends them
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
TASK-0051 triage (owner steer: rapid R&D, no hardening): carry to wave 3. Priority low: no hotplug planned in wave 3. TASK-0061 reworks the same held-packet list in filter-remus; purging a deleted sender's packets is cheap to do in the same change.
<!-- SECTION:NOTES:END -->
