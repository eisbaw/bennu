---
id: TASK-0111
title: 'Encoding choice per cut: pipelined xlz4 vs a wire-time heuristic (raw vs xlz4)'
status: To Do
assignee: []
created_date: '2026-12-14T06:19:19Z'
updated_date: '2026-12-14T23:28:08Z'
labels:
  - poc
  - wave-5
dependencies: []
priority: low
ordinal: 110000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner ask: decide when to use xlz4. The data says the trigger is not 'heavy RAM writes' (the writer is where xlz4 wins most: ~3 changed B/page, 4.5 MB raw/cut = 36 ms on 1 Gbit vs ~13 ms encode+decode) but wire time vs CPU time: raw wins on veth, xlz4 on 1 Gbit, raw is estimated (not measured) to win for the writer at 10 Gbit. Step 1, simpler, measure first: pipeline xlz4 (encode chunk n+1 while chunk n is on the wire) so the cost is max(encode, wire) instead of the sum; if that makes xlz4 at least equal to raw on every non-veth link, stop there. Step 2 only if needed: per-cut choice xlz4 if encode_est + ratio_est*bytes/bw + decode_est < 0.8 * bytes/bw. bw is an EWMA of send->ack, ratio and encode speed from recent xlz4 cuts, decode speed reported by the standby with its ACK; an occasional xlz4 probe cut keeps the estimates fresh while raw runs. The primary's shadow is updated on raw cuts too (memcpy of dirty pages), so switching needs no resync. Incompressible RAM falls back to raw by itself (ratio ~1).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [ ] #1 Shaped-link eval with a new 10 Gbit modifier: kv and writer on veth, 1 Gbit, 10 Gbit; raw, xlz4, pipelined xlz4 (and the heuristic if built), ~3 runs per cell, results and a verdict in eval/comparison.md
- [ ] #2 If the heuristic is built: on each link its hold p50 is within the range of the better fixed encoding; a planted always-wrong choice is caught as a hold regression in the eval, shown red then green
- [ ] #3 Mixed-encoding streams stay correct: the full-state oracle matches after a failover in a run that switches encoding mid-stream
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Fable backlog refinement 2026-12-14: low: for the MVP the encoding is one config setting chosen per link (raw on 10 Gbit, xlz4 at 1 Gbit and below, per eval/comparison.md). A per-cut heuristic waits for a real link.

Fable backlog refinement 2 (2026-12-15): stays low. Weather data point: bytes per cut stay about 280 KB whatever the link, so at 100 Mbit the hold p50 is wire time (26 ms) and at 10 Mbit 230 ms; xlz4 as the configured encoding below 1 Gbit is the MVP answer, measured by one weather-rate-100m run with --pages xlz4 when someone next runs the matrix.
<!-- SECTION:NOTES:END -->
