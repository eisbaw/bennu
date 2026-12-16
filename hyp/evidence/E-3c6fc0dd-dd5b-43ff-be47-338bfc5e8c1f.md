---
id: E-3c6fc0dd-dd5b-43ff-be47-338bfc5e8c1f
title: 'Reproduced 1 in 30 on master binaries (bennu-rig scenario, seeds 1-15 at load 6-10: 0/15; seeds 101-115 with 64 burners, load 49-70: 1/15, seed 110). Seed 110: idle 272 ms before the delayed epoch, batch first byte to whole 1500 ms, primary unprotected term 2 at unacked-ms 1062, detector never promoted. primary-repl.pcap: the primary sends 98 KB (initial window) and stops, retransmits the 45-byte head at +60/+166/+382/+806 ms, sends the remaining ~176 KB at +1.50 s when the delayed bare acks arrive'
tags: []
archived: false
created_at: 2026-12-16T09:24:39.965908463+00:00
updated_at: 2026-12-16T09:24:39.965919050+00:00
kind: evidence
source: /tmp/claude-1000/-home-agent-topics-remus/c257f021-a82d-4dd0-9211-58c492831ec9/scratchpad/flakeB/before-idle/summary, /tmp/claude-1000/-home-agent-topics-remus/c257f021-a82d-4dd0-9211-58c492831ec9/scratchpad/flakeB/before-load/summary, /tmp/claude-1000/-home-agent-topics-remus/c257f021-a82d-4dd0-9211-58c492831ec9/scratchpad/flakeB/before-load/run-110 (receiver.log, supervisor.log, capture/primary-repl.pcap)
locator: ''
observed_at: 2026-12-16T09:24:39.930716108+00:00
---
Passing runs: idle gap before the delayed epoch 19-118 ms, batch whole in under 1 ms. The stall needs the idle gap to exceed the stream RTO (50 ms floor, TASK-0148) several times: slow start after idle halves cwnd per RTO idle down to 10 segments; a ~260 KB batch then needs the standby bare TCP acks, which the plant delayed 1.5 s with everything else toward the primary.