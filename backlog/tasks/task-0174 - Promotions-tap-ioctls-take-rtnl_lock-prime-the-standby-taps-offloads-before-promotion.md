---
id: TASK-0174
title: >-
  Promotion's tap ioctls take rtnl_lock: prime the standby tap's offloads before
  promotion
status: To Do
assignee: []
created_date: '2026-12-16T02:22:25Z'
labels:
  - perf
  - lab
dependencies: []
priority: low
ordinal: 170000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
TASK-0173 (hyp H-e5ead024): the device-state load at promotion issues tap ioctls (TUNSETOFFLOAD, TUNSETVNETHDRSZ) that take the kernel's global rtnl_lock; with other network work on the host (on the rig: other rigs' netns/veth/tc) they waited 129-248 ms. Only worth doing if the lab shows RTNL holders on a real host: apply the guest's negotiated offloads and header length to the standby's tap ahead of promotion (fork), and skip unchanged values at load.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 device-load-stat on a lab host under its normal network activity shows whether rtnl_lock appears at all
- [ ] #2 if it does: promotion's device-state load issues no tap ioctl that changes nothing, measured blocked-in without rtnl_lock
<!-- AC:END -->
