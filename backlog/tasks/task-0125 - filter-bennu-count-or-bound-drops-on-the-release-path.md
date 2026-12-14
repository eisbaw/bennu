---
id: TASK-0125
title: 'filter-bennu: count or bound drops on the release path'
status: To Do
assignee: []
created_date: '2026-12-14T16:56:57Z'
updated_date: '2026-12-14T22:21:00Z'
labels:
  - hardening
  - wave-5
dependencies: []
priority: low
ordinal: 123000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
filter_bennu_flush passes released packets on with qemu_netfilter_pass_to_next(..., sent_cb NULL). If the tap cannot take them, they land in the peer's incoming queue, and net/queue.c qemu_net_queue_append{,_iov} drops a packet without counting it once nq_count reaches nq_maxlen (10000) with no sent_cb. Under the byte bound (4 MiB default) the queue can hold tens of thousands of small frames, so one release after a stall can pass 10000. Found in review of TASK-0061; the poc-taildrop journeys (32 KiB bound, about 300 packets) cannot reach it. Options: count these drops in x-bennu-queue, or bound held packets as well as bytes.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 A release of more than 10000 held small frames into a busy tap either loses none or counts every one it loses in x-bennu-queue
- [ ] #2 poc-taildrop's missing == dropped accounting stays exact
<!-- AC:END -->
