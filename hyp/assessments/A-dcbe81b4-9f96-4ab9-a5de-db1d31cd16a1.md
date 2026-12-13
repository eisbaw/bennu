---
id: A-dcbe81b4-9f96-4ab9-a5de-db1d31cd16a1
title: 'Assessment: falsified'
tags: []
archived: false
created_at: 2026-12-13T07:18:50.225580977+00:00
updated_at: 2026-12-13T07:18:50.226008928+00:00
kind: assessment
hypothesis: H-8cd0aef7-59c9-4b87-b743-6a0cec604e7f
judgment: falsified
confidence: null
evidence:
- E-4ada2bb5-aa6b-4227-ab73-1996534adb18
- E-0b2e7db7-a888-4613-bf99-1080f028c484
- E-0f3b8701-1526-4164-9d70-bc1931b42181
- E-cb9319f1-d3bd-41db-83be-8965d5607c5b
- E-5a006e44-b3e8-415d-9d88-1b5522419d46
- E-168be957-5c1c-472e-a267-516620a24125
- E-8ffc1f5f-1785-4614-97d1-d9e389943b7c
- E-9f9a90a1-0027-462a-b799-cfc3a3832992
criterion: F-e18474b7-8663-45d6-8059-b0a30f5726a6
based_on: 48c2bd1b1f66bd845816621f49f83d9769444cedb9f515ea3a8d530f8ccf1b64
supersedes: []
---
Falsified on the pre-registered cost criterion only: with one nsenter+tc spawn per command the driver's block (p50 4.5 ms) plus release with its drop check (p50 8.8 ms) take 13.3 ms per epoch, over the 10 ms threshold. Every correctness criterion held: no early frame in an honest 42-epoch KVM run, no drop or missing frame below the limit, 42/42 replication acks while frames were held; release latency p50 3.9 ms (under threshold). Predictions held: limit drops by skb bytes, second block breaks the boundary, throughput one txn per epoch cycle (22.6 vs 2749 txn/s), planted early release flagged by frame and epoch. Correctness re-stated as H (split) below.