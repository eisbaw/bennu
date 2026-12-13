---
id: H-2c11fe8e-27eb-4d9a-8fb8-1dcf9e9c55d0
title: Small delta batches cut the packet hold well below PoC-A (hold p50 under 60 ms vs 204), so the client RTO stays near its 200 ms floor and the next reply after promotion comes at the first retransmit step (split-next-reply p50 under 400 ms vs 602)
tags:
- poc-a2
- tcp
- hold
archived: false
created_at: 2026-12-13T09:52:18.120221471+00:00
updated_at: 2026-12-13T09:52:18.120223934+00:00
kind: hypothesis
scope: local rig, reference request/reply client, PoC-A2 journeys
assumptions: ''
lifecycle: draft
untestable_reason: ''
---
