---
id: TASK-0128
title: >-
  Network weather on the replication link: loss, jitter, burst loss, outages,
  flaps, asymmetry (netem + link down)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-14T20:41:15Z'
updated_date: '2026-12-15T22:31:38Z'
labels:
  - wave-5
  - eval
dependencies:
  - TASK-0067
ordinal: 126000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Owner: emulate network scenarios between the two QEMUs on the local rig, incl. pathological ones, before physical machines. The rig already shapes rate and RTT (netem, -1g/-1g5/-1g20, TASK-0101). Generalise to a 'weather' schedule on the primary-repl link (and optionally heartbeat/witness links), applied mid-run: rate ladder (10M, 100M, 1G, 10G), RTT and jitter, random and burst loss (netem loss gemodel), reordering, duplication, asymmetric (one direction only), outages of a given length (link down or 100% loss: shorter than detection, around it, longer), and flapping (repeated short outages). Each case declares its expected outcome in the manifest before running: no promotion and hold grows by X for short outages; a refused or fenced claim around the detection window; promotion with PASS for long ones; never two servers; never a released frame without its ACK. Measure hold p50/p99, cuts and bytes, false-promotion count, time to recover after the link heals. Limit: one kernel and one host CPU pool, so this tests the protocol and timing logic, not NIC or kernel behaviour on separate machines.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 A weather schedule in the scenario manifest (a list of {at, link, netem params | down | up}) applied by the rig mid-run; one short-outage case and one loss case in just e2e or a short recipe, the rest in just weather
- [ ] #2 Matrix run (~3 runs per case): rate ladder, jitter, random loss 0.1/1/5%, burst loss, 20/50/80/200/2000 ms outages, flapping, one-way loss; every case's checker verdict matches its declared expectation; table in eval/comparison.md
- [ ] #3 A planted 'release on send instead of ACK' is caught under loss (red then green)
- [x] #4 Impact table per weather condition (~3 runs each): replication bandwidth (MB/s, bytes/cut), hold p50/p99, guest pause, and failover with the primary killed during the condition (kill -> promoted, kill -> next client reply), against the clear-link baseline
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Owner 2026-12-15: after the matrix, impose the external network scenarios and measure their impact on bandwidth, failover latency etc.; added as an AC. Scheduled right after TASK-0067 (partition matrix).

Implemented (branch task-0128-weather). weather.rs: schedule {at_ms, label, netem args, ends both|from-node} per named case, rendered to the run's 'weather' file; every step is a netem change on both bands of a shaped primary-repl (heartbeat band without the rate); outages are loss 100% then cleared, so weather never lifts a fence. Rig log v3 event 'weather <link> <label>[ after-ack]' (FORMATS.md; a fence/kept-run fault). Rig::weather; fence journeys take Case::Weather{failover} or PrimaryKilled for -kill (condition from ack 2). Plant --plant release-on-send. Recipes: just weather (matrix + weather-report table), just weather-short (outage-20 and loss-1). Results in eval/comparison.md 'Network weather': all scenarios as declared except weather-burst (0/8 ride-outs: 6 safe needless failovers, 2 replication stalls; TASK-0148, hyp H-7675c370 supported, H-d7cfb9fa) and the release-on-send plant under 5% loss alone (declared FAIL, PASS 6/6: blind spot; journey.expected updated with the history in its comment; TASK-0149, hyp H-df235dc7). Plant red/green shown on a lossy WAN (25 ms each way, 1% loss): FAIL missing-id 6/6, control PASS 6/6. Fixed a latent rig bug on the way: wait_kill_ack fired drawn faults past its own ack when the client ran ahead, so a staged wait fired a restore twice. Burst ride-out stays declared PASS on purpose, so just weather reports it red until TASK-0148.

AC status: #1 met with one deviation: the schedule is a named case in weather.rs and the run's 'weather' artifact, not a field of the checker's manifest (the manifest declares the outcome). #2 not met: weather-burst never matched its declared ride-out (finding, TASK-0148). #3 not met as worded: caught under a lossy WAN (25 ms + 1% loss) 6/6, NOT under loss alone (0/6) - the delay does the work (TASK-0149). #4 met for the steady conditions; outages and flapping have no -kill variant (an outage of 50 ms+ is itself a failover, shown with its fault->promoted).

Merged c9db2df (gate exit 0, 456 s). Left In Progress: AC #2 (burst loss not as declared, TASK-0148) and AC #3 (plant caught on a lossy WAN, not under loss alone, TASK-0149) are open findings, not done. Close when those are decided.

COMPASS review 2026-12-16 (549de2d). Closed as done to the extent measured: AC2's one mismatch (burst) moved to TASK-0148/0150/0153 and is resolved there; AC3 (release-on-send under loss) is TASK-0149 (low).
<!-- SECTION:NOTES:END -->
