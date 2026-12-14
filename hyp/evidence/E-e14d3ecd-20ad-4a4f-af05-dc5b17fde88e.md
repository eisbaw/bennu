---
id: E-e14d3ecd-20ad-4a4f-af05-dc5b17fde88e
title: 'False detection with no sender gap over 50 ms: heartbeat H+1 was stamped on time but not heard within 50 ms; the next send came 46 ms later with 0 us run-queue wait and 0 major faults'
tags: []
data:
- D-095ff8ed-4016-41c7-839d-d1bcb4fea57c
- D-12dd325f-50a2-4aca-b477-728366acdf98
archived: false
created_at: 2026-12-14T09:00:03.092429074+00:00
updated_at: 2026-12-14T09:00:03.092449008+00:00
kind: evidence
source: target/eval/pin-cg-*/unpinned/eval-fused-writer-1g-tau10-16 (receiver.log detected last-heartbeat 526; supervisor.stderr heartbeat 528 sent-gap-us 46102 run-queue-wait-us 0 major-faults 0)
locator: ''
observed_at: 2026-12-14T09:00:03.050943021+00:00
---
Sender was not runnable for ~45 ms between stamping 527 and 528: blocked (in send_to, or elsewhere) or woke late; 527 either left late or was held on the path. Not a single CPU stall past 50 ms.