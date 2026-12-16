# Candidate comparison

**Baseline shift (TASK-0123):** every table in this file above the
section "Hot path: optimised rig build" was measured with an
unoptimised `bennu-rig` (opt-level 0; eval runs `target/debug`). From
that section on the rig is built with opt-level 3: supervisor CPU per
cut and hold are lower by about 1 ms, so compare across that line with
care.

Commit da571a8703b7, qemu 8d6dccdee31d;
host load (1/5/15 min) 16.07 36.10 62.32 before, 14.43 29.91 57.42 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s |
|---|---|---|---|---|---|---|---|---|
| fused | kv | 3 | 5.102..6.248 | 11.081..11.953 | 221.283 | 23.436 | 43.189..45.813 | 1605.985 |
| fused | txn | 3 | 4.966..6.676 | 9.813..13.748 | 223.863 | 11.440..13.292 | 40.457..48.273 | - |
| pocj | kv | 3 | 4.984..6.424 | 10.534..13.883 | 77.338..86.326 | 21.859..24.956 | 38.104..46.543 | 1628.600 |
| pocj | txn | 3 | 4.383..5.567 | 9.505..10.995 | 78.315..91.448 | 12.963..13.801 | 46.376..49.493 | - |

Controls (`just eval-table 3 1 "fenced-txn fenced-kv pocj-txn-rto5 pocj-kv-rto5 fused-txn-rto5 fused-kv-rto5"`),
the same commit; measurements only, not candidates:
host load (1/5/15 min) 12.85 28.31 56.16 before, 14.53 22.92 50.34 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s |
|---|---|---|---|---|---|---|---|---|
| fenced | kv | 3 | 4.684..8.003 | 10.037..16.777 | 220.781 | 20.670..25.437 | 34.670..48.221 | 1617.326 |
| fenced | txn | 3 | 4.211..5.257 | 8.621..11.906 | 216.516 | 12.428..14.515 | 44.000..52.340 | - |
| fused-rto5 | kv | 3 | 4.411..4.819 | 9.463..11.680 | 68.498..76.557 | 23.838..25.972 | 43.570..49.597 | 1579.732 |
| fused-rto5 | txn | 3 | 4.253..4.806 | 9.058..10.210 | 68.391..140.424 | 13.530 | 48.086 | - |
| pocj-rto5 | kv | 3 | 4.723..5.211 | 9.862..12.242 | 75.393..84.209 | 23.568..25.592 | 43.252..48.535 | 1613.010 |
| pocj-rto5 | txn | 3 | 4.573..6.452 | 9.134..13.728 | 67.623..84.284 | 11.459..13.852 | 40.549..50.213 | - |

Reading notes. Run with `just eval-table 3` (cells: fused and pocj on txn
and kv). Every run is the production path (fused x-bennu-cut, no vmdesc,
device-state delta, CRC-32C, output-bg, the standby's detector), judged
PASS by the checker, faulted on ack 150; pause, hold, MB/s and txn/s are
over the client's acks up to the fault. Workloads: txn (client only), kv
(2000 puts/s under a Zipf key law, `bennu_kv`); guest work/s is the
writer's own count from the guest console.

- fused: the TASK-0080 baseline, `poc-c-production` without its plant.
  The kill freezes the primary's QEMU and cuts its links; the standby
  promotes on detection alone (no witness). kill -> next reply is the
  client's TCP retransmit, about 200 ms after its send.
- pocj (TASK-0081, judged as `pocj-isolate`): the witness and fence path
  with the packet journal. The fault cuts every link of the primary in
  one batch (its QEMU keeps running, cut off); the standby detects,
  claims, the fence agent cuts the links again, the witness grants, the
  standby promotes, then re-emits the promoted epoch's held frames and
  injects the client frames journaled since the ack of its parent. The
  column is fault -> the client's first ack after the standby's first
  frame, so it includes detection (about 47 ms), fence and grant (about
  5 ms) and promotion (about 20 ms, of which about 8 ms is a test-only
  device-state resave, TASK-0096).
- Controls: fenced is pocj without the journal (the same fence path): the
  client's retransmit is back. -rto5 runs set the client's route
  `rto_min 5ms` (ip route) before it connects: fused-rto5 shows the
  failover without the retransmit floor but also without witness and
  fence; pocj-rto5 lands on pocj's numbers, so with the journal the
  client's timer no longer decides the reply.
- Host shared with other jobs; load as above (a 15-minute load above 50).

## PoC-H: page encodings (TASK-0077)

Run with `just eval-table 3 1 "fused-txn zlz4-txn xlz4-txn fused-kv zlz4-kv xlz4-kv fused-writer zlz4-writer xlz4-writer"`.
Columns added for PoC-H (earlier sections predate them): KB/cut, the supervisor's main-thread CPU per cut (trigger to release), the page encode (after cont), the standby's decode (before its ack) and apply (after it), and the bytes per shipped page that differ from the last shipped version (xlz4 only: it needs the shadow).

Commit e990caa0764c, qemu 8d6dccdee31d;
host load (1/5/15 min) 8.35 9.75 13.66 before, 10.01 8.06 11.91 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s | KB/cut | sup CPU ms/cut | encode ms | standby decode ms | standby apply ms | changed B/page |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fused | kv | 3 | 4.653..5.931 | 10.073..13.240 | 219.041 | 22.565..25.235 | 40.615..47.057 | 1626.984 | 534.239 | 2.115..2.726 | - | 0.001..0.001 | 0.427..0.509 | - |
| fused | txn | 3 | 4.933..5.307 | 9.727..12.011 | 218.934 | 12.120..13.520 | 43.087..48.962 | - | 277.982 | 1.957..2.149 | - | 0.001..0.001 | 0.307..0.484 | - |
| fused | writer | 3 | 8.610..11.528 | 25.446..35.033 | 239.430 | 95.758..119.217 | 21.391..26.633 | 79746.032 | 4506.339 | 7.203..8.920 | - | 0.001..0.002 | 2.840..4.833 | - |
| xlz4 | kv | 3 | 4.491..9.677 | 11.918..19.755 | 221.309 | 0.671..0.812 | 34.173..42.857 | 1620.278 | 16.671..19.780 | 2.705..5.923 | 0.836..1.819 | 0.607..0.798 | 0.323..0.424 | 143.692..194.675 |
| xlz4 | txn | 3 | 4.783..9.291 | 11.028..17.368 | 219.927 | 0.434..0.467 | 34.914..45.232 | - | 9.665..13.159 | 2.358..4.761 | 0.411..0.853 | 0.387..0.423 | 0.279..0.321 | 25.617..34.666 |
| xlz4 | writer | 3 | 7.972..9.740 | 32.536..40.334 | 246.996..260.085 | 1.026..1.192 | 18.766..20.965 | 81431.412 | 55.026 | 9.746..11.414 | 4.994..5.294 | 8.280..9.257 | 2.505..3.278 | 2.883..3.495 |
| zlz4 | kv | 3 | 4.717..5.199 | 11.667..14.284 | 221.315 | 3.852..4.322 | 38.133..44.219 | 1613.757 | 98.406..107.081 | 2.882 | 0.886 | 0.728..1.397 | 0.450..0.727 | - |
| zlz4 | txn | 3 | 4.777..9.623 | 11.926..17.523 | 220.105 | 2.445..3.006 | 35.634..43.219 | - | 69.066 | 2.625..4.064 | 0.598..1.065 | 0.391..0.509 | 0.325..0.369 | - |
| zlz4 | writer | 3 | 9.807..14.554 | 36.052..49.203 | 235.571 | 2.401..2.638 | 18.276..20.511 | 79210.952 | 129.499 | 6.865..10.705 | 1.983..3.491 | 8.881..14.525 | 3.236..4.869 | - |

Reading notes. fused is raw pages (today's bytes). zlz4 and xlz4 are the
same shipping path with `--pages`; xlz4 XORs each dirty page against the
version the standby holds (the supervisor's full shadow, 128 MiB) before
the zero marker and lz4. Ratios below are of the KB/cut columns.

- Bytes: xlz4 ships 25-30x less than raw on txn (10-13 vs 278 KB/cut)
  and kv (17-20 vs 534), 80x less on the RAM writer (55 vs 4506, which
  changes about 3 bytes per page and so flatters it). zlz4 is 4-5x on
  txn and kv, 35x on the writer (its pages are mostly zero runs).
  Changed bytes per kv page measured on the cuts, 144-195, agree with
  the guest profile (TASK-0087: mean 136 per 100 ms interval).
- Cost: the encode is 0.4-1.8 ms per cut on txn and kv after cont
  (outside the pause), 5 ms on the writer's 1100-page cuts; supervisor
  CPU per cut rises from 2-2.7 to 2.4-5.9 ms. The standby decodes before
  its ack: 0.4-0.8 ms on txn and kv, 8-15 ms on the writer, which is in
  the hold.
- Pause and hold: no gain on this rig, where the replication link is a
  veth and bytes are nearly free. kv hold p50 11.9-19.8 ms (xlz4) against
  10.1-13.2 (raw), overlapping; writer hold worse by the standby's decode.
  Kill -> next reply is unchanged (the client's retransmit).
- Dominance, here: xlz4 dominates zlz4 on txn and kv (5-6x fewer bytes,
  the same CPU); zlz4 keeps one thing xlz4 lacks, no shadow memory. Against
  raw, neither dominates on this rig: xlz4 trades 1-3 ms of CPU and a
  slightly longer hold for 25-80x fewer bytes. On a link that costs
  bandwidth (raw kv is 22-25 MB/s, xlz4 kv 0.7-0.8 MB/s) xlz4 should win
  on hold too; that needs the lab or a shaped link.

## Shaped replication link; PoC-G, K in flight (TASK-0101, TASK-0076)

The rig's replication link is a veth, where bytes are nearly free. Here it
is shaped with netem on both ends of `primary-repl`: a 1 Gbit rate cap each
way and half the round trip of delay each way (eval modifiers `-1g`,
`-1g5`, `-1g20`: RTT 0, 5, 20 ms; replacing the seed's drawn 0-2 ms
delay, so the older veth rows had a random RTT of 0-4 ms). Candidates on
the PoC-J path (fused cut, journal, fence): `pocj` (raw pages, K=1, the
default), `pocj xlz4` (`-xlz4`, PoC-H pages), `pocj k2` (`-k2`, PoC-G:
two batches in flight, squash-on-queue). New columns: link; the
standby's staging memory at a commit (the batch plus later batches
already queued on its socket), max over the window; cuts overlapped (cut
while the epoch before was unreleased) per run, out of the window's cuts.

Run with `just eval-table 3 1 "pocj-txn-1g pocj-txn-xlz4-1g pocj-txn-1g-k2 pocj-kv-1g pocj-kv-xlz4-1g pocj-kv-1g-k2 pocj-txn-1g5 pocj-txn-xlz4-1g5 pocj-txn-1g5-k2 pocj-kv-1g5 pocj-kv-xlz4-1g5 pocj-kv-1g5-k2"`:

Commit 49b14fc8a163, qemu 8d6dccdee31d;
host load (1/5/15 min) 5.68 5.90 5.61 before, 5.24 5.16 5.36 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | link | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s | KB/cut | sup CPU ms/cut | encode ms | standby decode ms | standby apply ms | changed B/page | standby staged KB max | cuts overlapped |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| pocj | kv | 1000mbit rtt 0ms | 3 | 4.632..9.815 | 12.052..20.062 | 78.900..98.544 | 19.987..22.597 | 32.414..40.324 | 1638.854 | 559.293..620.774 | 2.147..4.380 | - | 0.001..0.002 | 0.544..0.825 | - | 707.129..1925.155 | 0/149 0/149 0/149 |
| pocj | kv | 1000mbit rtt 5ms | 3 | 4.993..5.405 | 17.817..18.959 | 75.793..103.195 | 19.719..21.180 | 30.924..35.213 | 1612.261 | 605.527..641.937 | 2.298..2.774 | - | 0.001..0.002 | 0.541..0.642 | - | 792.454..1999.078 | 0/149 0/149 0/149 |
| pocj k2 | kv | 1000mbit rtt 5ms | 3 | 4.904 | 19.316 | 81.745 | 20.340 | 32.931 | 1630.867 | 618.933 | 1.294..1.802 | - | 0.001..0.001 | 0.507..0.591 | - | 809.696..944.367 | 0/149 0/149 0/149 |
| pocj k2 | kv | 1000mbit rtt 0ms | 3 | 4.895..9.840 | 13.328..21.046 | 82.459..105.289 | 19.355..23.579 | 30.762..41.887 | 1639.018 | 566.692..633.408 | 1.393..3.547 | - | 0.001..0.002 | 0.502..0.829 | - | 719.441..1912.893 | 0/149 0/149 0/149 |
| pocj xlz4 | kv | 1000mbit rtt 0ms | 3 | 4.442..9.924 | 8.299..19.025 | 78.047..109.565 | 0.636..0.960 | 33.667..52.530 | 1600.595 | 13.883..20.295 | 2.519..6.183 | 0.664..1.863 | 0.567..1.399 | 0.354..0.793 | 147.330..175.568 | 694.817..1990.821 | 0/149 0/149 0/149 |
| pocj xlz4 | kv | 1000mbit rtt 5ms | 3 | 4.919..5.239 | 14.571 | 77.077..90.346 | 0.657..0.838 | 38.524 | 1626.866 | 16.741..21.342 | 2.901..3.065 | 0.827 | 0.773..0.862 | 0.387 | 165.903..184.592 | 694.784..854.081 | 0/149 0/149 0/149 |
| pocj | txn | 1000mbit rtt 0ms | 3 | 4.328..4.887 | 8.839..9.807 | 76.380..84.826 | 13.400..14.464 | 47.952..51.611 | - | 279.171 | 1.799..2.025 | - | 0.001..0.001 | 0.283..0.358 | - | 492.857 | 0/149 0/149 0/149 |
| pocj | txn | 1000mbit rtt 5ms | 3 | 4.641..5.841 | 14.311..16.069 | 72.961..84.751 | 10.491..11.225 | 37.112..40.197 | - | 278.438 | 1.980..2.448 | - | 0.001..0.001 | 0.305..0.380 | - | 370.601..492.852 | 0/149 0/149 0/149 |
| pocj k2 | txn | 1000mbit rtt 5ms | 3 | 4.763..6.122 | 15.222..17.206 | 83.985 | 10.142..10.818 | 35.417..38.860 | - | 279.498 | 1.064..1.526 | - | 0.001..0.001 | 0.304..0.398 | - | 488.749 | 0/149 0/149 0/149 |
| pocj k2 | txn | 1000mbit rtt 0ms | 3 | 4.468..5.680 | 10.536..12.277 | 77.615..90.291 | 11.889..12.940 | 42.793..46.124 | - | 275.784 | 1.061..1.581 | - | 0.001..0.001 | 0.274..0.362 | - | 345.977..484.649 | 0/149 0/149 0/149 |
| pocj xlz4 | txn | 1000mbit rtt 0ms | 3 | 4.400..4.797 | 7.456..8.257 | 78.946..86.066 | 0.287..0.397 | 50.418 | - | 5.735..7.571 | 2.320..2.539 | 0.386 | 0.330..0.416 | 0.259..0.300 | 24.644..34.653 | 320.482..492.866 | 0/149 0/149 0/149 |
| pocj xlz4 | txn | 1000mbit rtt 5ms | 3 | 4.833..5.587 | 13.249..14.523 | 82.369..88.291 | 0.333..0.442 | 38.458..42.145 | - | 8.005..11.574 | 2.267..2.672 | 0.390..0.464 | 0.377..0.435 | 0.284..0.302 | 26.093..34.655 | 370.601..488.748 | 0/149 0/149 0/149 |

Extras, `just eval-table 3 1 "pocj-writer-1g pocj-writer-xlz4-1g pocj-kv-1g20 pocj-kv-xlz4-1g20 pocj-kv-1g20-k2"`:

Commit 49b14fc8a163, qemu 8d6dccdee31d;
host load (1/5/15 min) 6.16 5.38 5.42 before, 10.62 6.93 5.98 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | link | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s | KB/cut | sup CPU ms/cut | encode ms | standby decode ms | standby apply ms | changed B/page | standby staged KB max | cuts overlapped |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| pocj | kv | 1000mbit rtt 20ms | 3 | 5.249..7.263 | 34.750..37.518 | 78.837..89.702 | 16.213 | 20.595..22.120 | 1648.461 | 755.024 | 2.468..2.723 | - | 0.001..0.002 | 0.670..0.745 | - | 895.052..2027.770 | 0/149 0/149 0/149 |
| pocj k2 | kv | 1000mbit rtt 20ms | 3 | 5.127..7.444 | 35.360..39.242 | 79.200..92.148 | 15.841 | 20.058..21.748 | 1650.943 | 765.920 | 1.827..2.379 | - | 0.001..0.002 | 0.605..0.946 | - | 895.101..2191.925 | 0/149 0/149 0/149 |
| pocj xlz4 | kv | 1000mbit rtt 20ms | 3 | 5.072..8.225 | 30.498..37.378 | 79.750..97.821 | 0.589..0.642 | 21.258..24.260 | 1639.251 | 24.600..27.876 | 3.176..5.953 | 1.009..2.094 | 0.963..1.595 | 0.456..0.799 | 143.054..170.404 | 866.370..2163.189 | 0/149 0/149 0/149 |
| pocj | writer | 1000mbit rtt 0ms | 3 | 7.694 | 51.748 | 90.629 | 70.901 | 15.819 | 84149.088 | 4507.166 | 5.522 | - | 0.001..0.001 | 2.628..3.079 | - | 5602.330 | 0/149 0/149 0/149 |
| pocj xlz4 | writer | 1000mbit rtt 0ms | 3 | 7.739 | 29.860 | 96.171 | 1.339 | 23.807 | 83920.530 | 55.270..59.189 | 9.461 | 4.773 | 8.136..8.634 | 2.391..2.889 | 2.800..3.573 | 5618.757 | 0/149 0/149 0/149 |

K=1 regression anchor on the veth (`just eval-table 3 1 "pocj-txn pocj-kv"`), against the pocj rows at the top
(da571a8, a far busier host: kv hold 10.5-13.9, txn 9.5-11.0 ms; kv 534 KB/cut in PoC-H's fused row):

Commit 49b14fc8a163, qemu 8d6dccdee31d;
host load (1/5/15 min) 10.37 7.12 6.06 before, 7.53 6.85 6.02 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | link | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s | KB/cut | sup CPU ms/cut | encode ms | standby decode ms | standby apply ms | changed B/page | standby staged KB max | cuts overlapped |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| pocj | kv | veth | 3 | 4.616 | 9.697..10.927 | 79.763..89.956 | 24.846 | 46.570..49.506 | 1626.984 | 523.946 | 2.038 | - | 0.001..0.001 | 0.360..0.476 | - | 694.023 | 0/149 0/149 0/149 |
| pocj | txn | veth | 3 | 4.609 | 9.342..11.015 | 76.780..82.620 | 12.344..14.038 | 44.572..50.780 | - | 278.303 | 1.912 | - | 0.001..0.001 | 0.310..0.327 | - | 324.582..513.509 | 0/149 0/149 0/149 |

Reading notes.

- xlz4 vs raw. On 1 Gbit + 5 ms, kv hold p50 is 14.6 ms with xlz4 in
  all three runs against 17.8-19.0 raw (3-4 ms, about raw's 600 KB/cut
  on the wire at 1 Gbit, 4.8 ms, less the decode), and txn/s 38.5 against
  30.9-35.2. On 1 Gbit, RTT 0: txn hold 7.5-8.3 against 8.8-9.8; kv
  overlaps (8.3-19.0 against 12.1-20.1, noisy). At RTT 20 ms kv overlaps
  too (30.5-37.4 against 34.8-37.5): the round trip dominates. The RAM
  writer (4.5 MB/cut raw, 36 ms on the wire) shows the bandwidth cost
  plainly: hold 29.9 against 51.7 ms, 23.8 against 15.8 txn/s, though
  the writer flatters xlz4 (PoC-H). Bytes 25-80x fewer throughout. Costs
  of xlz4: supervisor CPU per cut about +0.5-1 ms on kv, the standby's
  decode before its ack (0.8-0.9 ms kv, 8 ms writer), and the 128 MiB
  shadow. Kill -> next reply is the same (PoC-J's detection, fence and
  promotion; about 75-110 ms).
- K=2 vs K=1. No cut overlapped in any run: with one synchronous client
  the next request waits for the release of the previous reply, and
  the kv and writer workloads emit nothing of their own, so output never
  waits behind a batch in flight. Hold is the same or slightly worse
  (txn RTT 0: 10.5-12.3 against 8.8-9.8; the 1 ms ack poll and the
  ack thread), staging the same order. The `sup CPU` column is not
  comparable for k2: it stops at the send, without the release. The
  mechanism itself works where batches do overlap (`pocg-inflight`:
  periodic 1 s cuts, a 1.2 s one-way delay; two in flight at the kill,
  PASS; `pocg-release-next` FAIL missing-id).
- The writer on a shaped 1 Gbit FIFO did not trip the 50 ms detector,
  although heartbeats queue behind a 36 ms batch; three runs only.
- The journal mirror (PoC-J) runs on its own unshaped link here.
- Host shared with other jobs; load as above (quieter than earlier sections).

Verdict, on these workloads:

| link | raw vs xlz4 | K=1 vs K=2 |
|---|---|---|
| veth | neither dominates (PoC-H) | not run (no overlap possible: as below) |
| 1 Gbit, RTT 0 | xlz4 dominates raw on hold (txn, writer), bytes and txn/s; kv hold overlaps | K=2 dominated (no overlap, hold equal or worse) |
| 1 Gbit, RTT 5 ms | xlz4 dominates raw on hold (kv, entirely below), bytes and txn/s; txn hold overlaps | K=2 dominated |
| 1 Gbit, RTT 20 ms (kv) | xlz4 at least equal on hold, far fewer bytes | K=2 dominated |

"Dominates" is on the user-facing metrics (hold, txn/s, bytes, kill ->
next reply). xlz4 always costs supervisor CPU, the standby's decode and
a full RAM shadow, so it is not a strict Pareto win; raw keeps those.
K=2 is dominated only for one synchronous client; a workload with output
while a batch is in flight (several clients, a chatty guest) is the
case it exists for and is not measured here.

## PoC-F: pre-ship rounds, retention tau and background interval B (TASK-0075)

Pre-ship rounds (`--preship R,K`, fork `x-bennu-preship`): while the
guest runs, every R after the last cut the dirty bitmap is synced and
cleared; a page that stays clean for K=2 rounds ships ahead of its cut
(retention tau = K*R to (K+1)*R; eval and silence modifier `-tau<ms>`,
R = tau/2), staged on the standby and folded into the batch's redo record
at its commit. `-b<s>` sets output-bg's background interval B. Fused
path, raw pages, 1 Gbit RTT 0 (`-1g`). New columns: pre-shipped % (of
the bytes, which include pre-ship messages; KB/cut too); silence:
variant, silent pre %.

Steady state, `just eval-table 3 1 "fused-kv-1g xlz4-kv-1g fused-kv-1g-tau10 fused-kv-1g-tau50 fused-kv-1g-tau200 fused-kv-1g-tau2000 fused-writer-1g xlz4-writer-1g fused-writer-1g-tau5 fused-writer-1g-tau10 fused-writer-1g-tau50 fused-writer-1g-tau200 fused-writer-1g-tau2000"`.
The host was at load 75-103 from other jobs; 12 of 39 runs failed, all
on the 50 ms detector (false promotion or the 250 ms kill-to-promoted
bound; tau2000, which ships nothing early, and plain fused failed too),
and their rows keep only the runs that wrote `measure`:

Commit 28cafcc13348, qemu 5c0ba845602f;
host load (1/5/15 min) 102.97 86.33 75.51 before, 82.79 95.56 86.96 after, 48 CPUs;
seeds 1..3, 12 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | link | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s | KB/cut | sup CPU ms/cut | encode ms | standby decode ms | standby apply ms | changed B/page | standby staged KB max | cuts overlapped | pre-shipped % |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fused | kv | 1000mbit rtt 0ms | 3 | 7.756..20.272 | 16.808..38.229 | 219.656..249.996 | 14.435..18.395 | 18.773..29.431 | 1513.341 | 629.202..774.090 | 3.252..3.536 | - | 0.002..0.003 | 0.770..0.909 | - | 1900.485 | 0/149 0/149 0/149 | 0.000 |
| fused tau10 | kv | 1000mbit rtt 0ms | 3 | 8.150..17.069 | 19.950..34.167 | 226.243..944.562 | 14.184..18.503 | 18.594..28.280 | 1474.759 | 658.664..767.922 | 3.476..3.706 | - | 0.003..0.003 | 0.823..0.970 | - | 1769.147..2295.281 | 0/149 0/149 0/149 | 0.000..0.756 |
| fused tau2000 | kv | 1000mbit rtt 0ms | 3 | 9.139..12.939 | 19.448..28.412 | 8.160..239.631 | 14.867..18.353 | 22.998..27.939 | 1494.436..1598.255 | 661.299..729.089 | 3.216..3.612 | - | 0.003..0.003 | 0.786..0.945 | - | 1867.594..2023.594 | 0/149 0/133 0/149 | 0.000 |
| fused tau200 | kv | 1000mbit rtt 0ms | 2 | 7.209..16.910 | 15.854..33.310 | 230.885..248.157 | 14.874..20.309 | 20.201..33.482 | 1466.645..1582.090 | 610.648..741.261 | 2.974..3.666 | - | 0.002..0.003 | 0.766..1.017 | - | 1979.273 | 0/149 0/149 | 0.000 |
| fused tau50 | kv | 1000mbit rtt 0ms | 3 | 8.558..16.741 | 18.423..32.492 | 238.223 | 14.624..19.000 | 19.667..29.543 | 1437.465..1573.089 | 647.453..748.557 | 3.296..3.641 | - | 0.003 | 0.796..0.953 | - | 2089.128..2451.200 | 0/149 0/149 0/149 | 0.000 |
| fused | writer | 1000mbit rtt 0ms | 3 | 12.864..29.756 | 61.243..94.560 | 10.437..278.646 | 25.532..56.723 | 12.594..18.788 | 77014.557 | 4529.954 | 7.488..7.887 | - | 0.002..0.003 | 4.582..12.685 | - | 4646.873..5701.568 | 0/149 0/45 0/77 | 0.000 |
| fused tau10 | writer | 1000mbit rtt 0ms | 3 | 11.739..19.922 | 61.696..77.746 | 4.693..564.805 | 21.018..55.977 | 12.025..33.175 | 78327.667 | 4521.444 | 7.404..8.455 | - | 0.002..0.002 | 4.059..10.918 | - | 4630.424..5626.730 | 0/149 0/21 0/149 | 0.000..0.364 |
| fused tau2000 | writer | 1000mbit rtt 0ms | 3 | 12.613..23.315 | 60.328..88.054 | 16.754..274.104 | 38.863..58.013 | 11.475..12.881 | 79473.798 | 4522.998 | 7.678 | - | 0.002..0.002 | 4.274..12.142 | - | 5606.348 | 0/149 0/112 0/149 | 0.000 |
| fused tau200 | writer | 1000mbit rtt 0ms | 3 | 12.084..31.487 | 59.196..96.636 | 5.739..286.963 | 29.945..57.706 | 12.720..15.737 | 77839.365 | 4523.260 | 7.548 | - | 0.002..0.002 | 4.228..12.190 | - | 4655.048..5697.497 | 0/149 0/63 0/149 | 0.000 |
| fused tau50 | writer | 1000mbit rtt 0ms | 3 | 11.605..21.118 | 58.322..79.746 | 5.590..296.177 | 46.237..57.542 | 10.222..12.816 | 75902.867..80494.845 | 4519.933 | 7.672 | - | 0.002 | 4.158..9.800 | - | 5614.544 | 0/149 0/149 0/148 | 0.000..0.021 |
| fused tau5 | writer | 1000mbit rtt 0ms | 3 | 11.976..29.224 | 60.066..93.545 | 1.121..684.915 | 39.377..58.780 | 8.624..15.838 | 74911.345..80198.906 | 4557.400 | 7.526..8.139 | - | 0.002..0.002 | 4.350..13.506 | - | 5602.234 | 0/149 0/149 0/110 | 0.472..1.235 |
| xlz4 | kv | 1000mbit rtt 0ms | 3 | 5.279..16.649 | 10.047..33.402 | 203.451..270.778 | 0.774..1.102 | 19.130..36.905 | 1482.213..1578.555 | 21.109..57.993 | 3.072..4.995 | 0.764..2.235 | 0.775..1.247 | 0.489..5.741 | 127.420..187.970 | 945.065..1998.818 | 0/149 0/149 0/149 | 0.000 |
| xlz4 | writer | 1000mbit rtt 0ms | 3 | 11.450..37.181 | 42.652..117.780 | 269.537..584.365 | 0.531..0.910 | 7.192..15.974 | 74462.052..80784.648 | 56.475..73.862 | 13.849..14.646 | 7.437..15.350 | 11.137..25.950 | 3.964..11.480 | 2.892..3.730 | 5630.961 | 0/149 0/150 0/149 | 0.000 |

First reply after a 16 s silence (`silence-bg-<walk|kv|set>-16s-1g[-b10][-tau<ms>]`,
a script loop over `bennu-rig scenario` and `bennu-rig silence-report`;
runs in target/pocf/silence-20261214T051020-2343941):

Commit 28cafcc13348, qemu 5c0ba845602f; host load 111.24 101.84 89.41 before, 85.96 79.07 75.82 after, 48 CPUs; seeds 1..3, 0 runs failed.
# Ranges are min..max over the runs of a cell (one value: within 5%).
# silent: cuts started inside the silence (per trigger) and their MB/s.
# reply batch: the first cut after the silence; rate = its dirty pages / time since the cut before.
# first hold: tap -> switch of the first guest frame after the silence; RTT: client send -> ack.
# variant: shaped link, background interval b<s>, PoC-F retention tau<ms>; pre %: of the silent bytes.
policy | writer | variant | T s | runs | silent cuts | silent MB/s | silent pre % | bg batch pages | reply trigger | reply pages | rate pages/s | reply MB | reply pause ms | reply cut-to-release ms | first hold ms | first RTT ms | steady hold p50 ms | steady RTT p50 ms
output-bg | kv | 1000mbit_rtt_0ms | 16 | 3 | background 15 | 3.666 | 0.000 | 948.000 | background | 980.000 | 973.965 | 4.022 | 9.526..43.220 | 52.326..91.559 | 52.258..95.030 | 52.970..95.911 | 15.084..29.060 | 15.861..25.764
output-bg | kv | 1000mbit_rtt_0ms,b10 | 16 | 3 | background 1 | 0.604 | 0.000 | 2353.000 | output | 2138.000 | 354.439 | 8.775 | 14.251..31.034 | 102.558..143.155 | 103.785..147.177 | 104.523..148.191 | 15.281..25.650 | 15.901..24.517
output-bg | kv | 1000mbit_rtt_0ms,b10,tau50 | 16 | 3 | background 1 | 4.791 | 98.821 | 180.000..203.000 | output | 341.000..362.000 | 56.532..59.923 | 1.400..1.486 | 6.552..25.622 | 40.599..87.449 | 41.478..95.222 | 46.548..101.612 | 18.810..39.851 | 19.434..38.198
output-bg | kv | 1000mbit_rtt_0ms,tau50 | 16 | 3 | background 15 | 7.396 | 89.485 | 193.000..205.000 | background, output | 156.000..385.000 | 155.469..384.159 | 0.640..1.580 | 10.937..19.282 | 25.783..48.698 | 29.849..57.646 | 36.896..69.495 | 19.446..27.288 | 20.118..30.157
output-bg | set | 1000mbit_rtt_0ms,b10 | 16 | 3 | background 1 | 0.283 | 0.000 | 1102.000 | output | 1117.000 | 183.696 | 4.585 | 8.409..31.207 | 55.926..87.272 | 57.249..94.473 | 58.080..96.367 | 56.500..75.431 | 57.142..76.994
output-bg | set | 1000mbit_rtt_0ms,b10,tau50 | 16 | 3 | background 1 | 0.409 | 33.650 | 1048.000 | output | 1231.000 | 202.620 | 5.052 | 11.268..33.973 | 68.861..96.788 | 69.867..101.339 | 74.370..114.325 | 55.970..79.719 | 56.014..80.457
output-bg | walk | 1000mbit_rtt_0ms | 16 | 3 | background 16, background 15 | 5.283..5.613 | 0.000 | 1364.000 | output, background | 170.000..1348.000 | 1345.126..2488.620 | 0.698..5.532 | 7.725..23.398 | 16.202..80.561 | 69.874..77.637 | 70.857..99.424 | 13.819..23.599 | 14.400..20.971
output-bg | walk | 1000mbit_rtt_0ms,b10 | 16 | 3 | background 1 | 2.148 | 0.000 | 8374.000 | output | 7982.000 | 1322.270 | 32.758 | 34.791..43.702 | 366.134..390.810 | 367.396..393.189 | 368.178..394.641 | 13.257..28.552 | 13.016..31.064
output-bg | walk | 1000mbit_rtt_0ms,b10,tau200 | 16 | 3 | background 1 | 3.439 | 96.233 | 425.000..505.000 | output | 356.000..405.000 | 59.318..66.906 | 1.461..1.662 | 8.241..38.270 | 89.293..154.133 | 90.801..156.651 | 91.665..163.389 | 14.301..30.326 | 14.835..32.413
output-bg | walk | 1000mbit_rtt_0ms,b10,tau2000 | 16 | 3 | background 1 | 3.442 | 69.830 | 4029.000 | output | 2747.000 | 455.753 | 11.274 | 24.997..33.686 | 188.345..230.987 | 192.597..232.387 | 193.588..233.692 | 13.672..30.304 | 14.170..33.872
output-bg | walk | 1000mbit_rtt_0ms,b10,tau50 | 16 | 3 | background 1 | 3.529 | 99.101 | 106.000..122.000 | output | 287.000..310.000 | 47.582..51.457 | 1.178..1.272 | 6.883..26.802 | 84.751..161.867 | 86.092..164.238 | 87.638..172.376 | 14.180..17.667 | 15.206..16.480
output-bg | walk | 1000mbit_rtt_0ms,tau200 | 16 | 3 | background 15 | 5.181 | 69.408 | 425.000 | output | 421.000..468.000 | 434.502..467.987 | 1.728..1.921 | 8.900..26.881 | 38.478..69.550 | 39.496..71.114 | 40.319..72.048 | 13.518..26.758 | 13.912..28.212
output-bg | walk | 1000mbit_rtt_0ms,tau2000 | 16 | 3 | background 15 | 5.158 | 0.000 | 1332.000 | background, output | 1334.000 | 1332.600 | 5.475..5.776 | 14.776..49.303 | 72.522..110.715 | 74.231..95.800 | 74.967..141.106 | 13.051..41.023 | 13.158..42.591
output-bg | walk | 1000mbit_rtt_0ms,tau50 | 16 | 3 | background 15 | 5.422 | 90.823 | 125.000 | background, output | 145.000..324.000 | 144.824..329.459 | 0.595..1.330 | 8.358..31.951 | 29.197..64.572 | 42.495..66.122 | 53.999..75.888 | 14.801..17.160 | 15.272..18.403

Guest work/s during the silence runs (per seed, the writer's own count):
walk 1312-1329 without pre-ship, 1288-1330 with it (any tau, B); kv
1624-1662 against 1625-1651; RAM writer (set, B=10) 83676-84335 against
80565-82110 with tau50, 2-4.5% slower (each round write-protects the hot
set again). In the eval runs the work rate is within the host-load noise.

Reading notes.

- Under a steady client (eval), cuts come every 30-50 ms, so a page is
  rarely clean for two rounds before the cut: pre-shipped 0-1.2% of the
  bytes at any tau, hold and KB/cut within the noise of fused. tau2000
  (at or above the cut interval) ships nothing early: the regression
  anchor holds (kv 661-729 against 629-774 KB/cut, writer 4523 against
  4530).
- The model's cliff (scratchpad tau/sim.py: everything streams once tau
  is under the hot set's 10 ms rewrite interval) did not show: a round
  costs 2-5 ms (QMP, sync, a scan of 32768 pages), and K=2 needs two
  clean rounds, so the effective tau stays above 10 ms; the RAM writer
  at tau5 pre-shipped 0.5-1.2%.
- The win is where the model put it, in silent-but-writing phases with
  a large B. Walking writer, B=10 s: first hold 367-393 ms without
  pre-ship (a 33 MB reply batch), 86-164 ms with tau 50-200 (1.2-1.7 MB
  tail; tau2000 193-232). B=1 s: 70-78 against 42-66 (tau50) and 39-71
  (tau200); tau2000 ships nothing (74-96). kv: B=10 104-147 against
  41-95; B=1 52-95 against 30-58. RAM writer: no gain (B=10 57-94
  against 70-101) and 1.4x the silent bytes.
- What is left of the B=10 reply is the standby's commit: folding about
  8000 staged pages into a 33 MB redo record takes 70-100 ms received to
  committed, against 35-38 ms for the same batch shipped whole, which
  waits 265-280 ms on the wire instead (TASK-0106).
- Bytes: pre-ship ships about what the walk dirties (B=10: 3.4-3.5 MB/s
  against 2.1 without); kv at B=10 4.8 against 0.6 MB/s, since its hot
  pages go out once per clean spell instead of once per 10 s.
- Pre-ship below the cliff fills the shaped FIFO, and heartbeats queue
  behind it (TASK-0104); with K=2 and R >= 3 ms it did not get there.

Verdict (1 Gbit, against the default path):

| phase | fused (raw) vs PoC-F | xlz4 vs PoC-F | PoC-J |
|---|---|---|---|
| steady client (kv, writer) | equal within noise (PoC-F ships nothing early) | xlz4 dominates both on bytes, kv hold overlaps | orthogonal (failover time); PoC-F not built on the fence path |
| silence, walk, B=1 | PoC-F tau50 dominates on first hold (42-66 vs 70-78) at the same MB/s and work | not measured (needs the XOR base for pre-shipped pages, TASK-0098) | orthogonal |
| silence, walk or kv, B=10 | PoC-F tau50-200 dominates on first hold (2-4x lower) for 1.6-8x the silent bytes | not measured | orthogonal |
| silence, RAM writer | PoC-F dominated (no gain, more bytes, 2-4.5% guest slowdown) | - | - |

PoC-F is not Pareto-dominated: it is the only candidate that lowers the
first reply after a silence of a writing guest. It stays a setting, off
by default; B=10 with pre-ship does not beat B=1 with pre-ship on the
first hold, so the default B stays 1 s. Next for it: staging off the
commit path (TASK-0106) and composition with xlz4 (TASK-0107).

## Promotion under host load: witness on every path, heartbeat band (TASK-0109)

Stress runs at a 1-minute host load steered to about 100 (before each
run the number of busy loops `sh -c 'while :; do :; done'` moves by
(100 - load)/2; 48 CPUs; the host's other jobs come on top). Cells
`fused-writer-1g` (4.5 MB batches on a 1 Gbit FIFO: 36 ms each),
`fused-writer-1g-tau10` (PoC-F pre-ship rounds fill the FIFO too) and
`pocj-kv-1g-xlz4` (the configuration we keep). Before: commit 14f29cf
(detection alone on the fused path, heartbeats in the batches' FIFO).
After: cf1d529 (every detector promotes through the witness's grant, the
shaped link carries heartbeats in a band of their own, the detector
expires only on an empty socket). The two arms ran interleaved per seed
and cell (seeds 1..10, runs in target/eval/stress-20261214T061145; gap
logging runs in target/eval/gaps-20261214T063420 and gaps2-20261214T064403,
not in git).

A false promotion here: the detector's last heard heartbeat precedes the
client ack that triggers the fault, so the heartbeat gap began while the
primary was untouched. (A fence run's fault stamp is unusable for this:
the rig stamps its cut after `tc` returns, 100+ ms late at this load,
TASK-0073.)

| arm | runs | false promotions | outcome of each | load at start (p50, max) |
|---|---|---|---|---|
| before, interleaved | 30 | 2 (both tau10) | FAIL promoted-before-kill: the standby served while the primary lived | 99.9, 125.5 |
| before, an earlier batch (60 fixed loops) | 18 | 1 (fused-writer-1g) | FAIL promoted-before-kill | 130-195 |
| after, interleaved | 30 | 1 (tau10) | the witness fenced the live primary first; the standby promoted and refused the primary's next batch (`refused 140 acks-stopped`); INVALID only because the eval rig still kills on ack 150 | 99.9, 125.5 |
| after + gap logging, tau10 only | 16 + 20 | 1 + 0 | as above | about 100, peaks 155 |

So 3 of 48 runs before, 2 of 66 after (tau10 alone: 2 of 16 before, 2 of
46 after). With counts this small the rate change is not significant;
what changed for certain is the outcome. Before, a false detection made
the standby serve next to a live primary; after, it costs a spurious
failover (fence, grant, takeover), never a second server.

Kill -> next reply (ms, PASS runs, sorted p50 and range) and kill ->
promoted (fused cells, the standby's RARP):

| cell | before p50 (range) | after p50 (range) |
|---|---|---|
| fused-writer-1g | 282 (273..574) | 287 (273..598) |
| fused-writer-1g-tau10 | 288 (279..1331) | 279 (261..313) |
| pocj-kv-1g-xlz4 | 166 (142..248) | 131 (96..197) |
| kill -> promoted, fused cells | 175 (82..1007) | 189 (100..305) |

The grant on the fused path costs about 14 ms of promotion (claim, the
fence agent's `tc` cut, grant); the client's retransmit hides it in kill
-> next reply. pocj's gain is within this host's noise; the heartbeat band
is the one change that could plausibly cause it (detection no longer
waits behind a batch).

What remains, from the gap logging (receiver: largest heartbeat gap per
second as sent and as received; supervisor: every send more than 3
periods late):
- Per-second largest receive gap over 285 windows at load ~100: p50 15
  ms, p99 31, max 39. In each large window the send gap matches the
  receive gap: the heartbeat thread waited for a CPU, the path did not
  hold it. Sender stalls of 34-39 ms showed in 20 runs.
- So the remaining false detections are most likely single sender stalls
  past 50 ms (unconfirmed: the two after the change ran before the
  supervisor logged its stalls, and none of the 20 runs with that log
  had a false detection). The band and the drain cannot help there: the
  heartbeat was not sent.
  N consecutive misses with a 10 ms period is the same as the 50 ms
  timeout. A timeout tied to recent jitter would not see an isolated
  stall coming (windows before it sit at 15-30 ms). Not adopted: the
  witness bounds the cost of a false detection to a failover, and the
  lever left is the sender's scheduling (a real-time heartbeat thread,
  or heartbeats from a component that does not share the guest host's
  CPUs), a lab question (TASK-0110).
- Liveness bound (last heartbeat -> RARP at most 250 ms): failed once
  after in the interleaved runs (282 ms), twice before in the earlier
  batch at load 130-195 (251, 264 ms), and once after at load 155
  (407 ms; the rig's cut came 650 ms after its kill stamp, TASK-0073).

## Socket split and a sender core under host load (TASK-0114)

The host has two sockets (Xeon E5-2697 v2, 12 cores and 24 CPUs per
socket; node 0 = CPUs 0-11,24-35). The rig pins with `taskset` only:
cgroup v2 delegates `cpu` but not `cpuset`, so no CPU can be kept free
of the host's other jobs. `BENNU_PIN_PRIMARY` / `BENNU_PIN_STANDBY` wrap
every command in that node's namespace (QEMU, supervisor, receiver, tc)
in `taskset -c`; memory follows by local allocation (the primary QEMU's
pages were all on node 0). `BENNU_PIN_HEARTBEAT=<cpu>` pins the
supervisor's heartbeat thread alone. Arms:

- unpinned: everything floats, the busy loops too;
- split: primary 0-4,24-28 (socket 0), standby 12-16,36-40 (socket 1),
  busy loops on the remaining CPUs except core 5 (CPUs 5 and 29);
- split-hb: split, with the heartbeat thread alone on CPU 5.

Method of TASK-0109: 1-minute load steered to ~100 with busy loops,
cells `fused-writer-1g`, `fused-writer-1g-tau10`, `pocj-kv-1g-xlz4`,
arms interleaved per seed and cell, 30 runs per arm per batch. Batch 1
(seeds 1-10) kept the loops in the rig's cgroup; batch 2 (seeds 11-20)
moved them to a user scope of their own, and the supervisor logged major
faults and its silence at exit too. A first batch whose loops were never
re-pinned (they floated in every arm) is left out of the table; its two
false detections are counted in the hyp evidence. Load at run start p50
98-102 per arm (min 72, max 140). Runs in `target/eval/pin-20261214T083958`
and `target/eval/pin-cg-*` (not in git); the per-run summary is hyp data
D-095ff8ed.

The supervisor logs every heartbeat sent more than 3 periods (30 ms)
after the previous one, with the run-queue wait the thread accrued in
between (`/proc/<tid>/schedstat`) and its major faults. A gap is *cpu*
when run-queue wait covers at least half its excess over one period,
*fault* with major faults, else *other* (asleep or blocked). A false
detection: its last heard heartbeat precedes the fault-triggering ack
by more than 1.5 periods (TASK-0109 used "precedes"; a heartbeat heard
1 ms before the ack flagged a true detection; the TASK-0109 counts do
not change under the new rule).

| arm | runs | false detections | sender gaps > 30 ms (cpu / other) | of them > 50 ms | largest | kill -> next reply p50, ms (fused-writer-1g / tau10 / pocj-kv-1g-xlz4) |
|---|---|---|---|---|---|---|
| unpinned | 60 | 2 | 19 (17 / 2) | 1 (other, 130 ms) | 130 | 282 / 298 / 145 |
| split | 60 | 0 | 12 (12 / 0) | 2 (cpu, 52 and 87 ms) | 87 | 283 / 292 / 142 |
| split-hb | 60 | 3 | 17 (17 / 0) | 2 (cpu, 56 and 59 ms) | 59 | 297 / 287 / 131 |

No gap had major faults (batch 2). Each false detection, by the sender's
gap after the last heard heartbeat:
- split-hb, twice: 56 and 59 ms, 46 and 59 ms of it run-queue wait, with
  the heartbeat thread alone on CPU 5 and no rig thread or loop there.
- unpinned: 130 ms with 0 run-queue wait: the thread was not runnable.
- unpinned: heartbeat H+1 stamped on time and not heard within 50 ms;
  the next gap 46 ms with 0 run-queue wait and no faults: blocked, most
  likely in `send_to` (H+1 is stamped before its send). The supervisor
  now logs a send that takes longer than one period (`send-us`).
- split-hb: unclassified, the supervisor exited after the promotion
  before its next send (the at-exit line came after that run).

Two sender stalls past 50 ms caused no false detection: one (52 ms)
overlapped the kill itself, and at 87 ms the standby's detector thread
was late as well (receive gap 133 ms) and found the heartbeat queued;
the detector expires only on an empty socket.

Reading:
- 0 of 60 with the split against 2 of 60 unpinned is not significant,
  and the split's sender stalls past 50 ms (two) match unpinned (one).
  Kill -> next reply is the same in every arm.
- A sender pinned to one CPU is no better: it cannot move away from
  whatever else lands there, and the host's other jobs do. Moving the
  busy loops out of the rig's cgroup did not remove the 46-59 ms waits
  (hyp H-1cedc1c5 falsified).
- H-4ed38c0c ("single CPU stalls of the sender past 50 ms, not the path
  or the receiver") is falsified as too narrow: most false detections are
  that, but one had no sender gap past 50 ms and two had the sender not
  runnable rather than waiting. Successor H-28268fb8: the sender does
  not send for 50 ms, by CPU wait or by blocking.
- Pinning stays opt-in (the env variables); it is not the rig default.
  The lever remains TASK-0110 (a real-time sender, or one off the guest
  host's CPUs), and on this host an isolated CPU needs privileges the rig
  does not have.

Pause/hold baseline with the split, no busy loops (host load from its
own jobs fell 100 -> 37 during these runs), seeds 1-3 interleaved, from
`bennu-rig eval-report` (`target/eval/pin-base-*`):

| cell | arm | pause p50 ms | hold p50 ms | kill -> next reply ms |
|---|---|---|---|---|
| fused-kv (veth) | unpinned | 6.6..7.8 | 13.3..15.0 | 222 |
| fused-kv (veth) | split | 7.6..8.1 | 14.1..15.4 | 224 |
| pocj-kv (veth) | unpinned | 6.4..7.8 | 13.0..14.2 | 112..134 |
| pocj-kv (veth) | split | 7.1 | 13.6..14.9 | 90..122 |
| pocj-kv-1g-xlz4 | unpinned | 6.5..7.7 | 12.3..13.9 | 105..185 |
| pocj-kv-1g-xlz4 | split | 7.2..8.0 | 13.3..14.6 | 100..140 |

The split is not a quieter baseline: pause and hold overlap, pinned at
most about 1 ms higher (ten CPUs per side, SMT siblings included, against
48 to float over).

## A kernel-answered probe before the claim (TASK-0113)

When the detector's timeout passes (and no late heartbeat waits in the
socket), the standby sends one ICMP echo to the primary's replication
address and waits up to 10 ms (`probe.rs`). An answer refuses the claim
before acks stop and re-arms the timeout; after 3 refusals in a row it
claims anyway, so a hung supervisor or QEMU on a live kernel (TASK-0072)
costs about 200 ms more, not an endless outage. Shaped links carry ICMP in
the heartbeat band. Method of TASK-0114: 1-minute load steered to ~100
with busy loops in their own cgroup, unpinned, cells `fused-writer-1g`,
`fused-writer-1g-tau10`, `pocj-kv-1g-xlz4`, arms interleaved per seed and
cell. Runs and scripts in the session scratchpad (not in git); the
falsifier data is hyp D-870fe9c5.

**Falsifier first (AC 1).** `ping -D -i 0.01` from the standby's namespace
to 10.0.1.1 during 90 runs without the probe (seeds 1-30, load p50 98,
64..123), compared per receiver `heartbeat-gaps` window (about 1 s):

| | per-window largest, p50 | p99 | max |
|---|---|---|---|
| heartbeat receive gap, ms | 15.1 | 31.7 | 54.0 |
| echo round trip, ms | 0.12 | 0.80 | 2.2 |
| gap between echo replies, ms | 17.0 | 84 | 198 |

In all 13 windows with a heartbeat gap of 30 ms or more the echo round trip
was 0.10-0.80 ms. These runs had 8 false detections (sender gaps 52-89 ms,
all run-queue wait); during each silence the primary side answered 4-8
echoes in 0.09-0.14 ms, none unanswered. The large reply gaps are the
pinging process's own stalls on the standby (round trips stay small), the
same CPU waits the heartbeat sender suffers. So echo gaps do not reach 30
ms when heartbeat gaps do: not falsified (hyp H-5e8fd023, supported 0.8).

**Caveat that bounds all of this:** on the rig both nodes share one host
kernel, and veth delivery runs in the sender's softirq. An answer here
proves the path is up and *a* kernel answers, not that a separate primary
host is alive. The lab (or two VMs) must repeat the falsifier before the
probe is trusted there; softirq deferral to ksoftirqd on a loaded real
host is untested.

**Before and after (AC 2).** Before: 4cbe968 plus the ICMP band filter
(no probe). Two interleaved batches (seeds 1-20 with a third arm at a
25 ms timeout, then seeds 21-40), load p50 93-99 per arm (max 188):

| arm | runs | false detections | claims refused (answered probe) | probe-cap | heard -> detected p50 ms |
|---|---|---|---|---|---|
| before, 50 ms | 120 | 3 | - | - | 50-51 |
| probe, 50 ms | 120 | 0 (+1, see below) | 4 | 0 | 61-62 |
| probe, 25 ms | 60 | 0 | 4 | 0 | 37-38 |

Kill -> next reply (PASS runs, p50 per batch):

| cell | before | probe 50 ms | probe 25 ms (batch 1) |
|---|---|---|---|
| fused-writer-1g | 279 / 289 | 282 / 292 | 280 |
| fused-writer-1g-tau10 | 284 / 308 | 280 / 295 | 281 |
| pocj-kv-1g-xlz4 | 123 / 92 | 98 / 86 | 130 |

Reading:
- 3 of 120 against 0 of 120 is not significant on its own, and the first
  batch saw no false detection in any arm. Each refused claim, though,
  is a timeout that would have been a spurious failover: every one had
  the probe answered in 0.09-0.19 ms, and heartbeats resumed before a
  second timeout (no cap reached). Together with the falsifier (8 of 8
  false detections had the primary answering throughout) the mechanism
  is clear; the rate needs more runs or a quieter control.
- The probe adds its 10 ms deadline (plus about 1 ms) to every true
  detection. The client's retransmit hides it on the fused cells; pocj
  moves within this host's noise.
- A 25 ms timeout with the probe: no false detection in 60 runs, 4
  refusals, detection 12-13 ms earlier than today's 50 ms without probe,
  but kill -> next reply did not improve: the fused cells wait for the
  client's retransmit (200 ms RTO floor), and pocj stayed in its noise.
  Not adopted; the timeout stays 50 ms.
- The +1: one probe run (and one before run) had a sender stall of
  69-84 ms while the seed was still being shipped; the detector then
  exited with "no generation held" before probing. The check now runs
  after the drain and the probe (not remeasured).
- One probe run at load 156-188 failed the gate oracle with
  `missing-frame` after a true detection (one frame emitted, not at the
  switch); unexplained, not tied to the probe so far (hyp).
## Promotion without the test-only resave; re-emit parsed before cont (TASK-0096)

The shipping path (no vmdesc, so no device compare) no longer saves the
standby's loaded device state back between load and `cont`; the journeys
that compare (non-production `poc-c-*`, crash points) still do. PoC-J's
re-emit (the promoted batch's held frames, the replay bound, the raw
links) is prepared on a thread from the moment acks stop, in parallel
with the claim and the promotion, and sent right after `cont`. Before:
master ca0ad3e; after: the branch. No busy loops (host load 4-9 from
other jobs), seeds 1-3 interleaved, debug build, ms:

| cell | arm | resave | cont -> re-emitted | fault -> re-emitted | kill -> next reply |
|---|---|---|---|---|---|
| fused-kv | before | 6.8..11.0 | - | - | 216..230 |
| fused-kv | after | 0 | - | - | 219..221 |
| pocj-kv | before | 10.6..13.1 | 15.0..20.4 | 108..120 | 47..56 |
| pocj-kv | after | 0 | 1.4..3.1 | 74..90 | 12..29 |
| pocj-kv-1g-xlz4 | before | 7.6..11.9 | 7.6..8.5 | 91..94 | 29..32 |
| pocj-kv-1g-xlz4 | after | 0 | 1.5..2.6 | 70..79 | 13..18 |

Fault = the rig's cut on ack K; detection (50 ms + the 10 ms probe) is
most of fault -> re-emitted. On the pocj cells kill -> next reply is
timed from the rig's `fence` stamp, which comes after `tc` returns and
so late (TASK-0073): read it as relative only. The fused cells wait for
the client's retransmit (200 ms RTO floor), which hides the 7-11 ms
saved there. At load ~100 the resave took about 40 ms and announced ->
re-emitted 11-170 ms (TASK-0113's stress runs), so the gain there should
be larger; not measured.

## Progress, not only a live thread: hung QEMU and hung supervisor (TASK-0072)

A heartbeat used to prove only that the supervisor's heartbeat thread
ran: a QEMU frozen under a live supervisor kept heartbeats going for
ever, and a frozen supervisor on a live kernel was claimed only after
the probe's cap of 3 refusals. Now:

- A fourth QMP monitor (`liveness.sock`). A supervisor thread asks
  `query-status` on it every heartbeat period. QEMU's main loop answers
  whether the guest is busy or idle, so an idle guest (no cut for 1 s)
  is not taken for a hung one.
- Each heartbeat carries `qemu-stall-us` (`detect::Stall`): how long a
  query has been outstanding, counted only over heartbeat samples at
  which no progress showed in schedstat: QEMU's main thread neither ran
  nor waited for a CPU, its vCPU thread did not wait for a CPU (the main
  loop may wait on the lock a starved vCPU holds) and the liveness
  thread did not wait for one (a reply not read yet). SIGSTOP and a
  deadlocked main loop accrue nothing and count; busy or starved does
  not.
- The standby detects at once, without the probe, on a stall of
  `QEMU_STALL` (200 ms) while it holds a generation (cause
  `qemu-stalled`). Not before: the seed's cut holds QEMU's main loop up
  to about 540 ms at load ~100.
- The probe's refusal cap is now a time bound, `SILENT_BOUND` (200 ms
  since the last heartbeat): an answered probe refuses only within it
  (cause `silent-bound` after it). A hung supervisor and a heartbeat
  thread waiting for a CPU look the same from the standby (no
  heartbeat, a kernel that answers), so here only time can tell them
  apart; 200 ms is above the longest sender stall measured (130 ms,
  TASK-0114) and keeps the old cap's effective bound.

**Two time bounds failed first (hyp H-5287c305, H-72784326, both
falsified).** Unanswered time alone, method of TASK-0113 (load steered
to ~100, cells `fused-writer-1g`, `fused-writer-1g-tau10`,
`pocj-kv-1g-xlz4`, seeds 1-10):

| stall counted as | bound | runs | false detections | largest stall while a generation was held, before the fault |
|---|---|---|---|---|
| unanswered time | 150 ms | 30 | 1 (`qemu-stalled` at 157 ms, load 114-121) | 117 ms in the other 29 |
| unanswered time | 300 ms | 30 | 1 (`qemu-stalled` at 311 ms, load 74-93) | 134 ms in the other 29 |
| without progress | 200 ms | 30 | 0 (2 true `qemu-stalled` after the fault: the fused cells freeze QEMU before the rig's late cut, TASK-0073) | 0 in every run |

In the 300 ms case the whole primary was starved: the heartbeat thread
had an 83 ms gap (73 ms of it run-queue wait), no cut came for 487 ms,
and the standby's detector read that heartbeat 187 ms late. QEMU was
alive and waiting for a CPU; only the scheduler can tell.

Journeys (rig log `freeze <node>-<process> after-ack K`, the fault of
a fence run): `fence-freeze-qemu` (in `just e2e`) and
`fence-freeze-supervisor` (`just freeze` runs both). SIGSTOP on ack K,
links up; each checks the cause and fault -> detected against its
stated bound plus 150 ms slack. Stated bounds: QEMU frozen,
`QEMU_STALL` + 3 heartbeat periods = 230 ms (a period until a query is
outstanding, one to the first sample without progress, one to the
heartbeat that reports it); supervisor frozen, `SILENT_BOUND` + the
50 ms timeout + the 10 ms probe deadline = 260 ms. Final mechanism,
seeds 1-5 run during the stress (load 93-114), debug build, ms:

| frozen | n | cause | fault -> detected | fault -> promoted (RARP) | fault -> next reply | verdict |
|---|---|---|---|---|---|---|
| QEMU | 5 | qemu-stalled 5/5 | 202..225 | 251..371 | 292..513 | PASS 5/5 |
| supervisor | 5 | silent-bound 5/5 | 200..219 | 278..516 | 453..967 | PASS 5/5 |

Detection stays within its bound under load; what follows it (claim,
fence, grant, redo, device load, `cont`, the RARP) is what grows with
load (in one 300 ms-bound run at load ~120 the fence agent's cut took
1.06 s and the device load 1.09 s). These journeys have no PoC-J
journal, so the reply waits for the client's retransmit.

Limits: the discriminator reads `/proc` of QEMU's threads, so the
supervisor must share QEMU's host and PID namespace (it does). A hung
main loop under a guest whose vCPU keeps waiting for a CPU on a
saturated host is counted as starved, not hung, for as long as that
lasts. Liveness of the vCPU itself (a guest that does not run) is not
judged: a stuck guest is replicated, not failed over.

Final stress: load at run start p50 105 (86-141), 30 runs, verdict PASS
30/30, no claim refused on an answered probe before a fault. Runs and
summaries in the session scratchpad (not in git); hyp H-c39dd66f.

## Promotion prepared while the claim is out (TASK-0112)

**Falsifier first.** The detector's promotion read serially: detect,
stop acks, claim, grant, redo, ROM blocks, device-state load, `cont`.
Stamped from `receiver.log` (`granted`, and the `self-promoted` line's
redo, blocks, `loaded-t`, `cont-t`) on master after TASK-0096 and
TASK-0072: grant -> `cont` was 10.5-37.6 ms in the six pocj runs below
(redo 1-4, blocks 2-5, device load 6-30), far above the ~2 ms that
would have ended the task.

**Change.** `promote::resident` is now `prepare_resident` (redo, ROM
blocks, device-state load, the test-only resave; nothing leaves the
host) and `cont` (`cont`, announce). Once the detector stopped acks, it
runs `prepare_resident` on a thread while it claims, and calls `cont`
(and so the PoC-J re-emit) only after the grant. It does not start
earlier: `migrate-incoming` works once per QEMU process, and a redo
racing the main loop's apply could tear the RAM file, so before the
probe confirmed and acks stopped the standby has touched nothing, and
a refused claim leaves it applying as before. A standby whose claim
is never granted stays loaded and paused (it promoted nothing; acks
stopped for good anyway).

Before: master 64b7164; after: the branch. Cells `pocj-kv` and
`pocj-kv-1g-xlz4`, seeds 1-3, arms interleaved per seed and cell, no
busy loops (host load 52-81 from other jobs), debug build, ms, median
(range):

| cell | arm | detected -> granted | grant -> `cont` | fault -> `cont` | fault -> next reply | kill -> next reply (verdict) |
|---|---|---|---|---|---|---|
| pocj-kv | before | 6.3 (5.5..11.9) | 10.8 (10.5..17.6) | 66.9 (63.3..78.4) | 73.8 (70.9..81.9) | 15 (14..29) |
| pocj-kv | after | 7.0 (5.6..24.1) | 8.9 (5.4..13.5) | 74.0 (68.5..93.8) | 79.3 (74.0..113.4) | 14 (11..35) |
| pocj-kv-1g-xlz4 | before | 5.6 (5.5..10.7) | 13.0 (12.0..37.6) | 76.0 (74.0..108.0) | 79.6 (77.6..124.3) | 17 (16..54) |
| pocj-kv-1g-xlz4 | after | 7.3 (5.8..7.6) | 5.4 (4.7..9.9) | 69.0 (68.1..74.8) | 72.9 (71.6..78.7) | 10 (8..14) |

Reading:
- grant -> `cont` falls by about the claim's own length (detected ->
  granted, 5.5-7.6 ms): the preparation (7-26 ms) now overlaps the
  claim, and the device load, which outlasts the claim, is what is
  left after the grant. Expected from the order of steps, not a free
  lunch: the saving is bounded by the claim.
- End to end the change is inside this host's noise: fault ->
  detected varied 34-62 ms between runs, more than the 2-8 ms saved.
  One after run (pocj-kv seed 1, load 76) had a slow claim (24 ms) and
  load (26 ms), possibly the two competing for a CPU; one sample.
- kill -> next reply is timed from the rig's late fence stamp
  (TASK-0073): relative only.

**A refused claim, then a real failover** (`pocj-refused-isolate`, in
`just freeze`): PoC-J isolate, but on ack ceil(K/2) the primary's
supervisor is stopped 100 ms (past the 50 ms timeout, inside the 200 ms
silent bound). Checked in the run: at least one claim refused on an
answered probe after the stall, a batch committed after the last
refusal, and the promoted batch that one or newer; judged by the
`pocj-isolate` line. Seeds 1-3 plus one functional run: PASS 4/4,
1-2 claims refused each, promoted batch = the newest committed after
the refusal (15, 24, 15, 15). The oracle here is the checker (every
acknowledged ID on the promoted node) and the gate oracle; the shipping
path has no vmdesc, so no full-state compare.

## PoC-I: the checkpoint stream as a log (TASK-0078)

The receiver's `--archive DIR` hard-links each committed redo record
(raw pages, whole device state) into a log after its ACK; a cursor is an
epoch. `crates/bennu-rig/src/archive.rs` folds a base (the seed or a
keyframe `key-K`) and the consecutive records up to G, newest page
version wins; compaction writes that fold as `key-G`. Eval cells with
`-log` archive every record and measure the log after the failover
(`archive` in the run dir); `-a<N>` kills on ack N instead of 150.

Hot path, `just eval-table 3 1 "fused-txn fused-txn-log fused-writer fused-writer-log"`:
Commit 6f9077b06254 (dirty: only the archive tmpfs limit, 8g to 16g), qemu 5c0ba845602f;
host load (1/5/15 min) 57.39 58.13 52.38 before, 37.16 50.50 50.34 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | KB/cut | sup CPU ms/cut | standby apply ms |
|---|---|---|---|---|---|---|---|---|---|---|
| fused | txn | 3 | 4.657..6.609 | 9.468..12.752 | 220.738 | 11.905..13.473 | 42.187..49.013 | 276.731 | 2.066..2.853 | 0.340..0.452 |
| fused log | txn | 3 | 4.648..7.586 | 9.626..14.063 | 218.807 | 11.018..13.565 | 37.880..48.763 | 280.045 | 1.987..3.066 | 0.300..0.425 |
| fused | writer | 3 | 8.454..12.718 | 25.292..32.101 | 234.378 | 104.672..123.167 | 23.306..27.494 | 4507.191 | 5.584..9.103 | 2.663..4.305 |
| fused log | writer | 3 | 7.989 | 23.655..27.332 | 234.373 | 114.591..130.288 | 25.574..29.088 | 4509.104 | 6.172..6.573 | 2.095 |

Log growth and compaction, one run each (`-log`), compaction of the
whole log into one keyframe at its newest record, measured in the rig
after the run (`archive.rs` `compact`, debug build):

| cell | records | window s | log GB | delta MB/s | append p50 / p99 / max | compact fold | key MB |
|---|---|---|---|---|---|---|---|
| txn, 3 runs, ack 150 | 153 | 3.1..4.0 | 0.076..0.078 | 14.0..17.3 | 21..27 / 44..68 / 74 us | 92..138 ms | 22.6 |
| writer, 3 runs, ack 150 | 153 | 5.2..6.0 | 0.72 | 117..133 | 23..25 / 38..52 / 84 us | 552..672 ms | 22.6 |
| txn, `-a4000` | 4008 | 94.3 | 1.49 | 15.6 | 26 / 59 / 1069 us | 1166 ms | 22.6 |
| writer, `-a1500` | 1504 | 55.1 | 6.92 | 125.1 | 26 / 44 / 483 us | 8008 ms | 22.6 |

Point in time restore, `just poci`: `poci-pitr` restores G = head-1
(seed and 6 deltas, 23 MB, folded in about 50 ms) into a fresh paused
QEMU's RAM file: equal to the primary's plain copy at G; the head
restored from `key-G` plus its one record: equal; the device state at G
loaded in that QEMU and saved back: equal modulo `devstate.ignore`;
G then promoted (primary killed, `cont`) and its guest answers a query.
`poci-pitr-wrong-squash` folds newest first: the oracle names 15 pages
by guest address, exactly the ones that fold changed
(`names-wrong-squash`); the honest fold of the same log stays equal.

Reading notes.

- Regression anchor (AC1): without `--archive` the receiver runs the
  code it ran before (one `if let` on the archive dir). fused txn and
  writer here land on PoC-H's numbers above (txn pause 4.9-5.3 then,
  4.7-6.6 now; hold 9.7-12.0 then, 9.5-12.8 now).
- Cost to the hot path: none measurable. The link happens after the
  ACK, so it is outside the pause and outside the hold by construction;
  it delays the receiver's next read by about 25 us p50, under 70 us
  p99, against a 10 ms (txn) to 25 ms (writer) hold. The log columns
  overlap the no-log columns everywhere; the writer-log row even reads
  faster (host noise at load 37-58). The standby pays tmpfs memory, not
  time.
- Growth: the log holds raw decoded records, so it grows at the raw
  replication rate, not the wire rate: about 15 MB/s on txn, 125 MB/s on
  the RAM writer (7 GB in 55 s). xlz4 would cut the wire 25-80x but
  cannot be logged (its batches are deltas against the standby's RAM),
  so a log that must stay small needs its own encoding (zlz4-style, per
  record) or compaction on a schedule.
- Compaction: the whole log folds to one 22.6 MB keyframe in every case:
  the guest's touched set (about 5360 pages) does not grow with time, so
  the keyframe is bounded by RAM while the log is not (66x smaller on the
  long txn run, 306x on the writer). The fold reads the log at about
  0.9-1.3 GB/s in a debug build: 1.2 s for 1.5 GB, 8 s for 6.9 GB.
- One outlier: the long writer run's kill -> next reply was 938 ms
  (detection to promoted 98 ms as usual, then 840 ms to the next reply).
  The archive is not on that path; it looks like a doubled client
  retransmit, not established.

Verdict (pruning). PoC-I is a capability, not a latency candidate:
archive, point-in-time restore and a delayed replica, at no measurable
cost to pause, hold or failover. Keep it as an option (`--archive`), off
by default. Before it is on by default it needs: a retention rule
(compact to a keyframe every K records and drop the records behind it,
or a byte budget), since raw growth is 15-125 MB/s of standby RAM; and a
per-record encoding if the log leaves RAM. Not built here: a delayed
follower as a running process (here: a cursor restored and promoted on
demand, one epoch behind), retention, compaction off the rig's process,
and disks.

## Scale sweep: RAM, vCPUs, and the dirty ring (TASK-0115)

Run with `just guest-smp` and `BENNU_GUEST=$PWD/result-guest-smp just eval-table 3 1 "fused-kv fused-kv-m1024 fused-kv-m4096 fused-kv-m8192 fused-kv-v2 fused-kv-v4 fused-kv-m8192-v4 fused-kv-ring"`.
New eval modifiers: `m<MiB>` guest RAM, `v<N>` vCPUs, `ring` KVM's
dirty ring (4096 entries per vCPU) instead of the bitmap. New columns:
QEMU's own split of the fused cut, p50: device save, the final dirty
sync with the bitmap snapshot-and-clear, and the scan of that snapshot
over every page plus the page write (`migration/bennu.c` `save-us`,
`sync-us`, `copy-us`). Every cell ran the SMP guest (`just guest-smp`:
SMP, ACPI, up to 8 CPUs), the 1-vCPU cells included; the rig checks
the guest's own CPU count against `-smp`. The gate's reference guest
stays uniprocessor (with SMP+ACPI, PoC-A's device compare saw a timer
interrupt pending in the standby's APIC, hyp E-832e49e1). The `fused`
row, 5.2-6.7 ms, matches the uniprocessor numbers above.

Commit 9b80f0d8f577 (dirty), qemu 5c0ba845602f;
host load (1/5/15 min) 42.47 57.91 74.10 before, 11.39 33.18 59.31 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).
| candidate | workload | link | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s | KB/cut | sup CPU ms/cut | encode ms | standby decode ms | standby apply ms | changed B/page | standby staged KB max | cuts overlapped | pre-shipped % | QEMU save ms | QEMU sync ms | QEMU scan+copy ms |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fused | kv | veth | 3 | 5.214..6.659 | 12.265 | 218.836 | 23.544 | 41.923 | 1623.506 | 548.602 | 2.344..3.076 | - | 0.001..0.001 | 0.479..0.692 | - | 805.521..2035.903 | 0/149 0/149 0/149 | 0.000 | 1.922..2.319 | 0.097..0.124 | 0.757..0.911 |
| fused m1024 v1 | kv | veth | 3 | 6.923..11.290 | 13.699..18.419 | 224.153 | 19.547..21.962 | 32.659..40.262 | 1603.960 | 542.376..602.538 | 2.315..3.275 | - | 0.001..0.001 | 0.481..0.805 | - | 792.468..2007.170 | 0/149 0/149 0/149 | 0.000 | 1.891..3.096 | 0.175..0.243 | 2.364..3.818 |
| fused m4096 v1 | kv | veth | 3 | 12.725..20.584 | 19.558..27.615 | 231.497 | 14.661..17.352 | 25.813..32.357 | 1612.265 | 535.742..571.798 | 2.275..3.309 | - | 0.001..0.001 | 0.481..0.771 | - | 809.625..1009.805 | 0/149 0/149 0/149 | 0.000 | 1.800..3.055 | 0.452..0.623 | 7.980..12.352 |
| fused m8192 v1 | kv | veth | 3 | 20.531..25.014 | 26.881..31.861 | 235.481 | 12.142..13.968 | 22.144..25.987 | 1624.835 | 538.523 | 2.267..3.094 | - | 0.001..0.001 | 0.494..0.677 | - | 767.764..899.260 | 0/149 0/149 0/149 | 0.000 | 1.793..2.200 | 0.816..1.012 | 15.432..17.618 |
| fused m8192 v4 | kv | veth | 3 | 22.056..36.565 | 28.012..43.699 | 245.974 | 14.557..18.091 | 18.920..24.274 | 1620.370 | 750.281 | 2.556..3.434 | - | 0.001..0.001 | 0.623..0.933 | - | 940.273..1104.429 | 0/149 0/149 0/149 | 0.000 | 2.207..3.552 | 0.843..1.046 | 15.648..26.607 |
| fused m128 v1 ring | kv | veth | 3 | 5.125..7.319 | 10.308..13.953 | 220.415 | 23.016..24.770 | 39.720..46.694 | 1614.350 | 534.029..583.346 | 2.191..3.167 | - | 0.001..0.001 | 0.502..0.734 | - | 714.426..1826.645 | 0/149 0/149 0/149 | 0.000 | 1.825..2.426 | 0.136..0.159 | 0.739..1.033 |
| fused m128 v2 | kv | veth | 3 | 5.474..8.522 | 11.107..15.776 | 221.979 | 24.638..28.903 | 36.237..45.702 | 1609.499 | 636.667..684.476 | 2.335..3.256 | - | 0.001..0.001 | 0.546..0.846 | - | 821.473..2101.615 | 0/149 0/149 0/149 | 0.000 | 1.960..3.041 | 0.096..0.130 | 0.814..1.158 |
| fused m128 v4 | kv | veth | 3 | 5.877..10.242 | 11.964..18.090 | 223.746 | 26.827..32.751 | 33.036..44.449 | 1585.406 | 741.753..817.512 | 2.335..3.534 | - | 0.001..0.001 | 0.617..0.948 | - | 899.502..2355.300 | 0/149 0/149 0/149 | 0.000 | 2.128..3.603 | 0.098..0.160 | 0.812..1.415 |

Full-state oracle (`scale-oracle-m<MiB>-v<N>[-ring]`: `poc-c-oracle`
with the kv store plus one 4 MiB page writer per vCPU, 12 cuts, the
cross-check at every cut, the full RAM compare at the last):

| point | runs | cross-check missed | RAM oracle |
|---|---|---|---|
| 8 GiB, 4 vCPUs | 3 | none | equal |
| 8 GiB, 4 vCPUs, ring | 1 | none | equal |
| 128 MiB, 4 vCPUs | 2 | none | equal |
| 128 MiB, 4 vCPUs, ring | 1 | none | equal |
| 128 MiB, 1 vCPU, ring | 1 | none | equal (two earlier runs void: the harness race below) |

Each eval run above is also a failover judged PASS by the checker
(8 GiB / 4 vCPUs included; the ring at 128 MiB, 1 vCPU).

Reading notes.

- **Pause scales with RAM, about 2 ms per GiB.** p50 5.2-6.7 ms at
  128 MiB, 6.9-11.3 at 1 GiB, 12.7-20.6 at 4 GiB, 20.5-25.0 at 8 GiB
  (1 vCPU). Almost all of the growth is QEMU's scan+copy: 0.8 -> 15.4-17.6
  ms, the per-page `physical_memory_snapshot_get_dirty` test over every
  page of the block (2M pages at 8 GiB), while the pages written stay
  about 540 KB per cut. The dirty sync itself grows only 0.1 -> 0.8-1.0
  ms; the device save does not grow. The hold follows the pause (12 ->
  27-32 ms) and the client's txn/s drops (42 -> 22-26).
- **vCPUs: no clear cost.** 128 MiB at 1, 2, 4 vCPUs: pause 5.2-6.7,
  5.5-8.5, 5.9-10.2 ms (overlapping ranges, the upper end rises); the
  SMP guest also ships more per cut (549 -> 742 KB/cut at 4 vCPUs;
  per-CPU kernel data is a guess, unmeasured). 8 GiB at 4 vCPUs: 22.1-36.6 ms against 20.5-25.0
  at 1 vCPU: overlapping ranges, the upper end up to about 45% higher;
  scan+copy 15.6-26.6 against 15.4-17.6 ms, a wider spread (host load 42).
- **Where it hurts.** Against the 5 ms baseline, 1 GiB adds 0.2-6 ms and
  4 GiB doubles to triples the pause. The cost is the O(RAM) scan, not
  copying: walking the snapshot by words (skip zero words) instead of
  testing each page would remove most of it; not done here (follow-up
  TASK-0122).
- **Seed cut.** The first cut reads all RAM (zero pages skipped): 0.18 s
  at 128 MiB, 7.4-10.4 s at 8 GiB (eval runs), a one-time pause when protection
  starts, and it faults in every page of the primary's RAM file.
- **Dirty ring.** Accepted on this host (Xeon E5-2697 v2, `kvm_intel
  pml=N`): QEMU enables it without its fallback warning and
  `calc-dirty-rate` in `dirty-ring` mode is allowed (refused with the
  bitmap). KVM's ring works on write-protect faults; PML only
  accelerates it. The fork's cut works unchanged in ring mode (QEMU
  reaps the rings in the final sync): 128 MiB ring pause 5.1-7.3 ms, the
  same as the bitmap, and the oracle is equal at 1 and 4 vCPUs and at
  8 GiB.
- **A harness race found on the way:** the oracle stopped the receiver
  after the last ack (committed) and before its apply finished, so the
  tail of a large last batch was missing from the standby's file
  (`differs-192-pages`, the cross-check silent). Not a tracking bug; the
  oracle and tracking runs now wait for `applied E`.
- Host shared, load as above (1-min load 42 before). Three runs per cell;
  ranges, not distributions.

## Egress queue bounded by tail drop (TASK-0061)

Run with `just taildrop` (one seed); the numbers below are seeds 1..3 of
`poc-taildrop` and one `poc-taildrop-unbounded` (host load 1-min 42-52).
`filter-bennu` drops a frame that would take its held bytes above
`max-held-bytes` (default 4 MiB; the journeys set 32 KiB). The guest
runs kv plus a UDP stream (50 x 60-byte datagrams every 50 ms, to its
subnet broadcast); after ack 15 the client holds, the standby's
receiver is stopped for 2 s, the client is let go once the filter
drops, and the run goes on to the kill on ack 40.

| run | max held B (bound 32768) | drops | missing at switch | guest TCP segments dropped | resume -> client's next ack ms | request -> reply ms | checker | gate oracle |
|---|---|---|---|---|---|---|---|---|
| seed 1 | 32760 | 2288 | 2288 | 7 | 2047.1 | 3777.9 | PASS | missing-frame only |
| seed 2 | 32760 | 2287 | 2287 | 7 | 110.4 | 1834.8 | PASS | missing-frame only |
| seed 3 | 32760 | 2287 | 2287 | 7 | 131.9 | 1859.5 | PASS | missing-frame only |
| unbounded (planted) | 246252 | 0 | 0 | 0 | 112.9 | 821.0 | PASS | PASS |

Reading notes.

- **Bounded, and the losses equal the counted drops.** Held bytes peak
  just under the bound. The frames the gate oracle sees emitted (QEMU's
  filter-dump, ahead of the queue) and never at the switch number exactly
  the filter's own drop count (a count, not frame identity; the run
  requires equality). The oracle still judges every frame that does
  leave: no early frame. About 590 of each run's drops are not the
  stall's: epochs 1-2, while the first checkpoint (the whole RAM)
  ships, already overflow the 32 KiB bound. A production guest with
  steady egress will see the same at protection start (4 MiB default).
- **TCP recovers on its own timer.** The client's request reaches the
  guest, whose ACK and reply meet a full queue and are dropped (7
  segments with retransmits). After the resume the next retransmission
  goes through (several were lost during the stall): 110-132 ms in two runs, 2.0 s in the third, where the
  guest's backed-off RTO fell after the resume. Lossless `sent_cb`
  backpressure would have released the reply at the resume; tail drop
  costs up to one backed-off RTO, as the owner accepted.
- **A byte bound lets small frames squeeze in.** In two earlier runs
  with 1000-byte datagrams and a 256 KiB bound, the slack under the bound fit the guest's small TCP
  segments and none was dropped; the journeys use 60-byte datagrams so
  the TCP path is exercised. With WireGuard every frame is a UDP
  datagram of similar size, so this matters less there.
- The unbounded plant holds 246 KB, which the run's held-bytes check
  names; nothing is dropped and both oracles pass.

## Hot path: optimised rig build, no trigger-path query, where the pause goes (TASK-0123)

Run with `just eval-table 3 1 "fused-kv pocj-kv"` before (master
f7aecd264e2a, rig at opt-level 0) and after (the same plus
`[profile.dev.package.bennu-rig] opt-level = 3` and the trigger's first
queue watch one `WATCH` out), qemu 3db00883d65d, uniprocessor guest.
Host load (1/5/15 min): before 85.29 84.04 79.77 -> 133.01 94.84 83.60,
after 83.19 92.03 88.25 -> 57.60 83.42 85.55, 48 CPUs; seeds 1..3, 0
runs failed.

| candidate | workload | rig | pause p50 ms | hold p50 ms | kill -> next reply ms | txn/s | sup CPU ms/cut | QEMU save / sync / scan+copy ms |
|---|---|---|---|---|---|---|---|---|
| fused | kv | opt 0 | 7.420..8.608 | 15.118..15.979 | 230.804..243.279 | 29.531 | 3.039..3.347 | 2.714..2.979 / 0.137..0.147 / 1.096..1.223 |
| fused | kv | opt 3 | 7.646 | 12.825..14.577 | 220.778 | 38.040..41.228 | 1.924..2.045 | 2.608..2.881 / 0.135 / 1.016..1.137 |
| pocj | kv | opt 0 | 6.572..11.335 | 12.474..22.216 | 67.169..112.495 | 24.781..37.057 | 2.527..3.242 | 1.987..3.038 / 0.119..0.169 / 0.886..1.267 |
| pocj | kv | opt 3 | 7.086..9.653 | 13.665..16.738 | 72.839..77.500 | 31.818..40.145 | 1.929..2.163 | 2.666..2.940 / 0.135..0.148 / 1.043..1.177 |

Where the pause goes: p50 per run from `bennu-rig poc-report <run>`
(stop sent -> QEMU's `stopped-t` after `vm_stop`; QEMU's own save, sync
and scan+copy; the rest of `stopped-t`..`cont-t`; `cont-t` -> the
reply read). Ranges over 3 runs, ms.

| runs | pause | stop -> stopped | save | sync | scan+copy | other in QEMU | cont -> reply |
|---|---|---|---|---|---|---|---|
| fused-kv, opt 0 | 7.49..9.20 | 3.05..3.96 | 2.72..2.98 | 0.14..0.15 | 1.10..1.23 | 0.01 | 0.50..0.69 |
| fused-kv, opt 3 | 7.75..8.00 | 3.08..3.13 | 2.63..2.87 | 0.14 | 1.04..1.14 | 0.01 | 0.50..0.63 |
| pocj-kv, opt 3 | 7.10..9.65 | 3.04..3.98 | 2.69..2.93 | 0.14..0.15 | 1.06..1.18 | 0.01 | 0.46..1.03 |
| fused-kv, SMP guest, 1 vCPU | 6.91..7.36 | 2.78..3.00 | 2.75..2.82 | 0.13..0.14 | 1.06..1.10 | 0.01 | 0.42..0.49 |
| fused-kv, SMP guest, 4 vCPUs | 6.83..8.14 | 2.33..3.02 | 2.28..3.11 | 0.13..0.15 | 0.97..1.32 | 0.01 | 0.54..0.65 |

(SMP rows: `BENNU_GUEST=$PWD/result-guest-smp just eval-table 3 1
"fused-kv fused-kv-v4"`, host load 53.66 81.30 84.82 -> 47.90 75.13
82.51.)

Reading notes.

- **The optimised rig takes about 1.1 ms of supervisor CPU off every
  cut** (fused 3.0-3.3 -> 1.9-2.0 ms, pocj 2.5-3.2 -> 1.9-2.2), most of
  it `devdelta::encode` over the ~79 KB device state between resume and
  ship. The hold follows on fused (15.1-16.0 -> 12.8-14.6 ms); pocj's
  ranges overlap (a noisy before run reached 22 ms). The pause does not
  change: it is QEMU's. The txn/s rise is partly the lower load of the
  after runs. Cost: an incremental rebuild of bennu-rig 6.8 -> 9.5 s, a
  full one 78 s.
- **No queue query before a queued trigger.** Before, every entry to the
  output trigger asked `x-bennu-queue` first (153 queries in 153 cuts per
  fused run, from `gate-qmp.log`); after, none on fused runs, 19 per pocj
  run (the stall watch during the fault, where nothing cuts). Its time
  saving is inside the hold ranges above, not separately measured.
- **The stop handoff is the largest single part of the pause**: 2.3-4.0
  ms p50 from the supervisor sending `x-bennu-cut` to QEMU's stamp after
  `vm_stop`, against 2.3-3.1 ms of device save. It covers the QMP read
  and dispatch on QEMU's main loop and `vm_stop` (kicking each vCPU out
  of KVM and waiting for it, plus run-state notifiers). It is not larger
  at 4 vCPUs. The in-QEMU remainder outside save, sync and copy is 0.01
  ms; `cont` and the reply 0.4-1.0 ms. The existing stamps cannot split
  dispatch from `vm_stop`; a QEMU stamp at command entry would.
- **Pinning did not help** (one 3-seed run, `BENNU_PIN_PRIMARY=24-35`,
  load ~48-50): fused-kv pause 9.04-10.74 ms, hold 15.7-18.7 ms, worse
  than unpinned; on this shared host twelve CPUs are not quieter than
  the scheduler's choice. No priority run: raising priority needs
  privileges the rig does not have.
- Host shared and loaded (1-min load 48-133). Three runs per cell;
  ranges, not distributions.

## Cut: the dirty snapshot walked by words (TASK-0122)

Run with `just guest-smp` and `BENNU_GUEST=$PWD/result-guest-smp just
eval-table 3 1 "fused-kv fused-kv-m1024 fused-kv-m4096 fused-kv-m8192
fused-kv-m8192-v4"`, rig 44f89a5 (opt-level 3, so not comparable with
the TASK-0115 rows above), before on qemu 3db00883d65d (per-page test of
the snapshot), after on qemu 4ddef1939d0 (`x-bennu-cut`,
`x-bennu-preship` and a failed cut's re-mark visit only the set bits of
each bitmap word). SMP guest in every cell. Host load (1/5/15 min):
before 77.57 66.11 68.53 -> 81.63 75.87 71.64, after 75.29 68.94 68.75
-> 78.98 69.50 68.40, 48 CPUs; seeds 1..3.

| cell | qemu | pause p50 ms | hold p50 ms | txn/s | QEMU sync ms | QEMU scan+copy ms |
|---|---|---|---|---|---|---|
| 128 MiB, 1 vCPU | before | 7.521..14.879 | 13.155..27.720 | 23.501..40.046 | 0.137..0.161 | 1.009..1.415 |
| 128 MiB, 1 vCPU | after | 6.957..9.191 | 11.869..17.074 | 34.208..44.248 | 0.119..0.127 | 0.699..0.803 |
| 1 GiB, 1 vCPU | before | 12.074..16.090 | 20.248..29.175 | 23.274..28.518 | 0.219..0.246 | 2.766..3.885 |
| 1 GiB, 1 vCPU | after | 6.811..11.731 | 12.064..20.457 | 29.264..43.776 | 0.224..0.236 | 0.703..0.828 |
| 4 GiB, 1 vCPU | before | 20.404..28.674 | 27.930..49.299 | 15.078..24.682 | 0.494..0.588 | 8.624..11.657 |
| 4 GiB, 1 vCPU | after | 7.037..12.065 | 12.114..20.037 | 27.487..42.706 | 0.554..0.609 | 0.766..0.860 |
| 8 GiB, 1 vCPU | before | 22.247..33.341 | 27.813..48.744 | 14.443..25.686 | 0.837..1.006 | 15.797..18.119 |
| 8 GiB, 1 vCPU | after | 8.943..11.695 | 14.849..19.985 | 28.761..36.338 | 1.004..1.147 | 0.929..0.983 |
| 8 GiB, 4 vCPUs | before | 23.268..46.635 | 29.966..59.703 | 9.820..22.946 | 0.873..1.155 | 16.600..25.362 |
| 8 GiB, 4 vCPUs | after | 8.166..14.148 | 14.055..20.633 | 29.323..39.835 | 0.965..1.062 | 0.984..1.200 |

Full-state oracle `scale-oracle-m8192-v4` on the after build (kv plus a
4 MiB page writer per vCPU, 12 cuts, cross-check at every cut, full RAM
compare at the last): 3 of 3 runs equal, cross-check missed 0 pages in
all 36 cuts. Also on the after build, seed 1: `poc-c-oracle` equal,
`poc-c-clear-dirty-bit` names its page (0x19b0000),
`poc-c-fail-after-clear` and `crash-mid-preship` as expected,
`eval-fused-kv-tau10` (pre-ship rounds) PASS.

Reading notes.

- **The O(RAM) scan is gone.** Scan+copy at 8 GiB 15.8-18.1 -> 0.93-0.98
  ms (1 vCPU), 16.6-25.4 -> 0.98-1.20 ms (4 vCPUs); it now follows the
  pages written (a few hundred per cut), 0.7-1.0 ms from 128 MiB to 8
  GiB. The pause at 8 GiB falls from 22-33 to 8.9-11.7 ms and the hold
  from 28-49 to 15-20 ms; txn/s at 8 GiB doubles.
- **8 GiB against 128 MiB, the same eval-table run (TASK-0122 AC 1):**
  pause p50 range 8.94..11.70 against 6.96..9.19 ms, both ends within
  2.5 ms. Per seed: +0.7, +4.7 and +2.5 ms; seed 2's excess is the stop
  handoff (5.2 against 2.9 ms; host noise, it does not scale with RAM).
  What still grows with RAM inside QEMU is the dirty sync, 0.12 -> 1.0-1.1
  ms at 8 GiB (KVM's bitmap read and clear), plus about 0.2 ms of copy.
- **The 128 MiB row improves too** (scan+copy 1.0-1.4 -> 0.7-0.8 ms):
  the per-page test cost about 0.3 ms even there.
- **Before, one run failed** (128 MiB seed 3): the liveness bound at high
  load, heartbeat -> promoted 391 ms against 250 ms, with a 371 ms
  device-state load (the known E-297ee2da class); the checker said PASS.
- **Not changed:** the seed cut still reads all RAM (7-10 s at 8 GiB)
  and faults in every page of the primary's RAM file.
- **A plant flake, not this change:** `crash-mid-preship-apply-early`
  ended `whole` instead of `torn` on 2 of 3 seeds both before and after
  (hyp E-931b74f4); it is not in `just e2e`.
- Host shared, load ~70-80. Three runs per cell; ranges, not
  distributions.

## Pause: the monitor's byte-at-a-time read and the 1024-entry virtio queue state (TASK-0082)

Run with `just eval-table 3 1 "fused-kv pocj-kv"` (uniprocessor guest,
128 MiB) and `BENNU_GUEST=$PWD/result-guest-smp just eval-table 3 1
"fused-kv-m1024-v4 pocj-kv-m1024-v4"` (SMP guest, 1 GiB, 4 vCPUs), rig
7c92211 plus the new stamps. Before: qemu b6cd754dcbd (4ddef1939d0 plus
the stamps only); after: qemu b17b94ffbdd. Host load (1/5/15 min),
48 CPUs: 128 MiB before 82.99 78.56 66.25 -> 72.83 76.31 66.35, after
70.18 75.56 66.43 -> 61.37 72.46 65.91; SMP before 59.80 71.76 65.75 ->
71.26 72.82 66.62, after 77.87 74.12 67.18 -> 60.97 69.75 66.16. Seeds
1..3, 0 runs failed.

| cell | qemu | pause p50 ms | hold p50 ms | txn/s | QEMU save / sync / scan+copy ms |
|---|---|---|---|---|---|
| fused-kv, 128 MiB, 1 vCPU | before | 6.808..15.354 | 13.540..26.456 | 24.379..39.720 | 1.901..3.264 / 0.096..0.150 / 0.553..1.084 |
| fused-kv, 128 MiB, 1 vCPU | after | 2.904..7.014 | 6.755..13.919 | 35.357..57.299 | 0.966..1.284 / 0.112..0.139 / 0.580..0.771 |
| pocj-kv, 128 MiB, 1 vCPU | before | 7.642..13.494 | 15.208..24.048 | 24.783..37.628 | 1.999..2.906 / 0.113..0.139 / 0.603..0.921 |
| pocj-kv, 128 MiB, 1 vCPU | after | 2.672..4.896 | 6.702..10.497 | 40.369..57.027 | 0.801..1.223 / 0.100..0.126 / 0.500..0.747 |
| fused-kv, 1 GiB, 4 vCPUs | before | 9.103..12.892 | 14.836..21.240 | 28.190..33.616 | 3.429..3.699 / 0.268..0.291 / 1.044..1.153 |
| fused-kv, 1 GiB, 4 vCPUs | after | 4.346..7.433 | 10.624..13.959 | 36.088..43.930 | 1.421..1.829 / 0.246..0.277 / 0.851..1.011 |
| pocj-kv, 1 GiB, 4 vCPUs | before | 10.114..19.499 | 16.671..31.272 | 21.784..34.343 | 3.382..4.247 / 0.259..0.294 / 1.076..1.269 |
| pocj-kv, 1 GiB, 4 vCPUs | after | 4.800..7.102 | 11.113..13.847 | 35.475..44.659 | 1.574..1.709 / 0.264 / 0.927..1.028 |

Where the pause goes, p50 per run from `bennu-rig poc-report <run>`,
ranges over the 6 runs (fused and pocj) of each guest, ms. New QEMU
stamps in the `x-bennu-cut` reply: `entry-t` (handler entered),
`paused-t` (first stop notifier: vCPUs paused), `cpusync-us` (the
register read inside the save), `notified-t`, `started-t`.

| runs | pause | dispatch (sent..entry) | vCPUs pause | stop notifiers | save | of it cpusync | sync | scan+copy | cont..reply |
|---|---|---|---|---|---|---|---|---|---|
| 128 MiB, 1 vCPU, before | 6.81..15.53 | 2.12..4.34 | 0.09..0.14 | 0.52..0.89 | 1.90..3.27 | 0.09..0.18 | 0.10..0.15 | 0.55..1.08 | 1.17..2.17 |
| 128 MiB, 1 vCPU, after | 2.68..7.01 | 0.20..0.38 | 0.08..0.13 | 0.52..1.09 | 0.80..1.28 | 0.09..0.19 | 0.10..0.14 | 0.51..0.77 | 0.34..1.23 |
| 1 GiB, 4 vCPUs, before | 9.17..19.58 | 2.43..3.18 | 0.17..0.50 | 0.86..3.06 | 3.39..4.37 | 0.39..0.63 | 0.26..0.29 | 1.05..1.29 | 0.74..2.06 |
| 1 GiB, 4 vCPUs, after | 4.37..7.51 | 0.22..0.68 | 0.15..0.42 | 0.74..1.52 | 1.43..1.86 | 0.36..0.56 | 0.25..0.28 | 0.85..1.04 | 0.59..1.52 |

Reading notes.

- **The stop handoff was the QMP monitor reading one byte per
  syscall.** strace of the primary: the monitor I/O thread did one
  `recvmsg` of 1 byte, a `ppoll` and an event-notifier write per byte of
  every command (QEMU's QMP `can_read` returns 1 so it can suspend after
  each command); a trace stamp at the in-band enqueue put 2.2 ms between
  the supervisor's send and the parsed command, 0.13 ms from there to
  the dispatcher. The fork now parses a whole read when OOB is off
  (commands still run one at a time, in order). Send to handler entry:
  2.1-4.3 -> 0.2-0.7 ms. An idle QEMU's `query-status` round trip: 0.79
  -> 0.42 ms p50. The `cont..reply` part shrank too (before, the monitor
  thread was busy reading other monitors byte by byte).
- **The device save was virtio's 1024-entry queue arrays.** Per section
  (`vmstate_downtime_save`, one traced 128 MiB run): virtio-net 1.86 ms,
  ich9_ahci 0.21, ICH9LPC 0.12, vmmouse 0.11, cpu 0.07, the rest under
  0.02 each. `vmstate_virtio`'s virtqueues subsection and virtio-pci's
  modern state now save a count and the entries up to the last non-zero
  one (3 of 1024 for virtio-net). Save: 1.9-3.3 -> 0.8-1.3 ms (1 vCPU),
  3.4-4.4 -> 1.4-1.9 ms (4 vCPUs). A stream-format change: the standby is
  the same fork; a stock QEMU cannot load it.
- **The vCPU register read is small:** cpusync 0.09-0.19 ms at 1 vCPU,
  0.36-0.63 at 4 (one `run_on_cpu` per vCPU), not the 1.3 ms TASK-0080
  estimated.
- **Tried and dropped:** kvmclock's stop handler reading all registers
  instead of the TSC alone (one `run_on_cpu` per vCPU fewer per cut). At
  1 vCPU the time only moved from the save to the stop notifiers
  (pause 3.16-7.24 ms, load ~55); at 4 vCPUs the stop notifiers grew to
  1.6-6.1 ms and the pause to 6.7-13.7 ms (load 63-80). No gain shown;
  not kept.
- **What is left at 1 vCPU (about 3 ms):** stop notifiers 0.5-1.1
  (kvmclock's TSC read and `KVM_GET_CLOCK`, the STOP event to four
  monitors), save 0.8-1.3, scan+copy 0.5-0.8, cont and reply 0.3-1.2,
  dispatch 0.2-0.4. At 4 vCPUs the per-vCPU handoffs (`run_on_cpu` for
  the TSC, the register read and `KVM_KVMCLOCK_CTRL` on resume) add
  about 1-2 ms and the pause stays above 5 ms in 4 of 6 runs.
- **txn (the AC's workload), after only:** `just eval-table 3 1 "fused-txn pocj-txn"`, host load 28.80 42.20 56.11 -> 32.27 40.90 54.93 (lower than the kv runs): fused pause p50 2.607..2.879 ms, hold 6.287..7.866; pocj 2.359..3.037, hold 6.472..8.466.
- **Per section after** (one traced 128 MiB fused-kv run): virtio-net 1.86 -> 0.035 ms; ich9_ahci 0.14, ICH9LPC 0.07, vmmouse 0.06, cpu 0.04 are now the largest.
- Planted check: `just virtio-save` runs `poc-c-drop-vq` (every cut
  leaves out virtio-net's queue state from the TX queue on): checker
  FAIL reply-timeout query-failed, and the device compare names
  virtio-net's `virtio` field (the standby's load finds VQ 1
  inconsistent and marks the device broken). Not in `just e2e`: 32 s a
  run against the 10 min budget.
- Host shared and loaded (1-min load 55-83). Three runs per cell;
  ranges, not distributions.

## Live seed: RAM copied while the guest runs (TASK-0127)

Run with `just guest-smp` and `BENNU_GUEST=$PWD/result-guest-smp just
eval-table 3 1 "fused-kv-m8192 fused-kv-m8192-ls2"` (before: the first
cut reads all RAM with the guest stopped; after: `ls2`, two live seed
passes, `--live-seed 2`), 8 GiB, 1 vCPU, SMP guest. The seed columns are
read from `supervisor.log` (`seed-pass` lines and the epoch 1 record):
first-cut pause = epoch 1 stop sent .. cont returned (as `pause` in the
table); seed total = first pass started (before: the first cut's
trigger) .. epoch 1 released; bytes = seed messages plus the first
batch. Before: rig 6987e35 + this change, qemu with `x-bennu-seed-pass`
added (the cut path unchanged), host load 55.01 54.96 59.94 -> 36.92
50.64 57.93. After: final code (qemu reads no page in a pass; the
supervisor skips the RAM file's holes), host load about 40-50, 48 CPUs.
Seeds 1..3, 0 runs failed.

| cell | first-cut pause ms | seed total s | seed MB (passes + first batch) | pass 1 s (of it: QEMU, BQL held) | pass 2 ms |
|---|---|---|---|---|---|
| before, 8 GiB | 7943, 8362, 10538 | 8.62, 8.99, 11.37 | 162.5-162.9 (one batch) | - | - |
| ls2, 8 GiB | 3.8, 7.2, 16.4 | 0.73, 0.95, 1.11 | 165.6-167.7 + 0.84-1.11 | 0.69-1.05 (0.065-0.131) | 10-36 |

The steady-state rows of the same runs (`pause p50`, `hold p50`, after
the seed) are unchanged: before 3.5-8.3 / 7.5-14.6 ms, ls2 4.3-8.5 /
8.7-16.6 ms, overlapping.

Full-state oracle (`poc-c-live-seed-oracle`: two passes while the walking
writer runs, the RAM compare at the first cut, before a later batch
could repair a miss; cross-check at that cut): 128 MiB equal on seeds
1..3, 8 GiB (`poc-c-live-seed-oracle-m8192`, SMP guest) equal, cross-check
silent. Planted (`poc-c-live-seed-skip-pass`, the last pass cleared in
QEMU and never sent): names-skipped-pass on seeds 1..3 (49-83 pages
differ, every one in the skipped pass; the cross-check names one too).
Failover right after a live seed: each `ls2` eval run above is a
failover the checker judged PASS, and `eval-pocj-kv-m8192-ls2` (the
fence path, 3 seeds) also PASS, kill -> next reply 63-77 ms.

Reading notes.

- **The first protected cut pauses for the last pass only:** 3.8-16.4 ms
  at 8 GiB against 7.9-10.5 s; it carries 0.8-1.1 MB (the pages
  dirtied during pass 2), the before seed 163 MB. The 16.4 ms run is the
  host (its steady-state pauses ranged to 8.5 ms).
- **Two corrections on the way, both visible in the numbers.** First
  version: QEMU skipped zero pages itself, reading all 8 GiB under the
  BQL (7.4-9.0 s per first pass): vCPUs ran, but everything that needs
  the main loop stalled (the guest's console printed nothing for 10 s,
  guest work/s fell from about 1500 to 335-525 over the run). QEMU now
  only clears the bitmap and writes the index (65-161 ms for 2M pages);
  the supervisor reads. Second: the supervisor read all 8 GiB through
  its mapping, which also allocates every hole of the tmpfs RAM file
  (8.0-8.6 s per first pass). It now asks the file for its data ranges
  (`SEEK_DATA`/`SEEK_HOLE`) and reads only those: 0.69-1.05 s, and the
  primary's RAM file stays sparse. A write that races either step marks
  its page dirty again (the clear came first), so a later pass or the
  first cut carries it.
- **What the seed still costs:** until TASK-0135 the output was held
  from the gate's install until the first cut was acknowledged, so a
  client waited for the whole seed (0.7-1.8 s here). Since TASK-0135
  output flows until the first cut; see "Output through the seed".
- **Not the default.** `--live-seed N` is a setting (eval `ls<N>`); the
  gate's journeys still seed with the stopped first cut, except the two
  live-seed oracle journeys.
- Host shared, load 40-60. Three runs per cell; ranges, not
  distributions.

## Output through the seed (TASK-0135)

The queue used to hold from its install, before the standby QEMU, the
receiver and the supervisor started, until the first cut was acked. It
protected nothing: until generation 1 is committed there is nothing to
fail over to. Now the rig adds `filter-bennu` switched off and the
supervisor switches it on (`hold` in `gate.log`) right before its first
cut.

Measured with a pinger (`bennu-rig pinger`, `pinger.rs`): ICMP echoes
from the client namespace to the guest, one at a time, 10 ms apart,
from guest boot (rejoin: from just before the gate install) until the
supervisor's `ready`. The guest's kernel answers, so each reply is gated
guest output. Longest round trip = longest wait for any guest frame
across the seed (`seed-hold`). Steady hold p99 = tap -> switch of the kv
client's frames after `ready`, in the same run (`policy-report`). The
rejoins run no client after `ready`, so the eval rows above give their
steady reference. `--live-seed 2`, kv guest, shipping path, 1 vCPU, 8 GiB
on the SMP guest, seeds 1..3, host load 10-20. Before: branch
task-0135-seed-output with the pinger only (b80d206 behaviour); after:
the change.

| case | before: longest wait ms | after: longest wait ms | steady hold p99 ms (before; after) |
|---|---|---|---|
| eval-fused-kv-ls2 (128 MiB, first protection) | 822, 689, 715 | 0.4, 2.8, 4.8 | 11.7, 14.8, 17.1; 10.2, 12.6, 14.5 |
| eval-fused-kv-m8192-ls2 (8 GiB, first protection) | 1241, 1398, 1819 | 131, 133, 133 | 9.5, 12.5, 16.8; 14.6, 13.1, 15.8 |
| rejoin-full (128 MiB, re-protection) | 334, 457, 1057 | 2.5, 0.9, 7.5 | - |
| rejoin-full-m8192 (8 GiB, re-protection) | 876, 798, 666 | 102, 59, 85 | - |

Reading notes.

- **128 MiB: the seed no longer holds output.** The longest wait fell
  from 0.3-1.1 s to under 8 ms, below the steady p99.
- **8 GiB: 59-133 ms remain, and the gate is not the cause.** In every
  8 GiB run the longest echo was sent within a few ms of seed pass 1's
  `x-bennu-seed-pass`. That command holds QEMU's main loop for 111-135 ms
  (dirty sync 14-35 ms plus the index scan of 2M pages, 91-92 ms), and
  the guest's frames cannot reach the tap meanwhile. The gate was
  switched on 0.1 ms before the first cut (seed 1), long after. AC #1
  (within 2x steady p99) is met at 128 MiB and not at 8 GiB, and the rest
  is QEMU's seed pass, not output commit.
  TASK-0152 moved the walk off the main loop; see "Seed pass 1 off the
  main loop".
- The first-cut window (hold to ack 1) is a few ms with a live seed. A
  stopped first cut (no `--live-seed`) still holds output for that whole
  cut, by design: that cut is the first protected one.
- `seed-and-first-cut-ms` of the rejoins (332-1060 ms before, 473-950
  after) did not shrink: the seed itself is unchanged, only the hold is
  gone.
- One before-run (8 GiB, seed 3) failed the gate oracle with
  `unknown-frame`. An echo reply emitted while the queue was being
  installed was dumped before the `install` stamp and released after
  it: the install window in FORMATS.md "Gate gaps", hit because the
  pinger ran across the install. With the queue installed passing, such
  a frame leaves at once, so the window is microseconds instead of the
  whole seed.
- Planted `poc-c-late-hold` (queue switched on before the second cut):
  gate oracle `early-frame` for epoch 2 in 3 of 3 runs (66-70 frames
  early). The journey verdict is PASS by design, since the kill lands
  after epoch 2 is acked. `poc-c` without the plant: PASS 3 of 3, gate
  PASS.

## Rejoin of the fenced old primary: delta against a full live seed (TASK-0116)

Run with `bennu-rig scenario rejoin-<delta|full>[-m8192] --seed 1..3`
(8 GiB on the SMP guest; `just rejoin` runs the 128 MiB set plus the
second failover). Each run is a `pocj-isolate` journey (judged PASS as
it), then: the old primary's QEMU is stopped and asked for its dirty set
(`x-bennu-dirty`: dirty since its last cut, plus what that cut carried);
the falsifier diffs its RAM file against the generation the standby
promoted (kept at promotion, `--keep-generation`); the old QEMU is
killed, its replication link (only) unfenced, a fresh standby QEMU and a
receiver start on its node, and the new primary's supervisor live-seeds
it (2 passes). Delta: the old RAM file is kept, the new primary tracks
its dirty pages from the redo on (`--track`), and pass 1 ships that set
plus the old primary's (`--seed-base`). Full: a fresh file, pass 1 every
non-zero page (TASK-0127's live seed). Re-protected = old dirty set read
+ kill .. first cut acknowledged by the rejoined standby. Rig 3463974 plus
the rejoin step (branch task-0116-rejoin, then uncommitted), qemu c27ba91954b; host load 44.28 51.58 59.60
before, 31.18 41.97 53.84 after, 48 CPUs; 12 of 12 runs passed.

| cell | re-protected ms | of it: start the standby QEMU | seed + first cut | seed MB |
|---|---|---|---|---|
| delta, 128 MiB | 1166, 1172, 1296 | 736-966 | 308-421 | 4.0-4.1 |
| full, 128 MiB | 1129, 1152, 1213 | 728-793 | 373-410 | 22.2 |
| delta, 8 GiB | 1371, 1433, 1650 | 1267-1546 | 87-102 | 4.2-4.5 |
| full, 8 GiB | 1989, 2070, 2308 | 1231-1507 | 681-826 | 159.3 |

The old primary's dirty set is read in 2-11 ms. At 128 MiB the seed +
first cut includes the reference copy of RAM the compare needs (test
only, not taken at 8 GiB).

Falsifier (AC 1), all 15 runs above and the 3 `rejoin-falsify` runs:
49-101 pages differ between the old primary's RAM and the promoted
generation, none outside its named set (56-147 pages). Control: the
dirty bitmap alone leaves 17-59 of them outside, the old primary's last
cut, which the standby never committed; so the in-flight batch is
needed, and the check can fail.

Full-state oracle (AC 2): the rejoined standby's RAM equals the new
primary's at the first cut after the rejoin, delta and full, 128 MiB,
3 runs each. Second failover (`rejoin-delta-failover`, seeds 1..3): the
new primary is killed on the fresh client's ack K (12, 21, 12), the rig
promotes the rejoined old primary; the client ends `done` on its one
connection (123-138 acks), no acknowledged ID is missing on the
promoted node, next reply 215-219 ms after the kill.

Reading notes.

- **Delta saves the seed, not the restart.** At 8 GiB the seed and
  first cut fall from 0.68-0.83 s to 0.09-0.10 s and the bytes from
  159 MB to 4.3 MB, but starting the standby QEMU (plus the link
  restore) takes 1.2-1.5 s of the 1.4-1.6 s; at 128 MiB both variants
  are the QEMU start. Against the stopped seed before TASK-0127 (8-11 s
  at 8 GiB) both are far ahead. Next step if re-protection time
  matters: start the new standby QEMU before killing the stopped old
  one (both only map the RAM file), which would take the start off the
  path; not tried.
- **The old primary's set added nothing on this rig** (`base-added-pages`
  0 in every delta run): the guest is deterministic, and the new
  primary, restarted from the same generation and running longer than
  the old one did after it, rewrote a superset of the same pages. A
  planted delta without that set was equal too, so it was dropped as a
  void plant; the set is the safety net for guests whose two copies
  diverge (anything driven by its own clock or by input the old primary
  alone received), which this rig does not produce. The falsifier is
  what shows the set is complete.
- **Known gaps:** one batch in flight only (`--inflight` above 1 would
  need every uncommitted cut's set); refused after pre-ship rounds
  (their handed-out pages are not recorded); a crashed old host has no
  dirty set (full seed then); no lineage or term check on the rejoined
  standby (a new receiver starts at generation 0); the second failover is
  the rig's own promotion (no detector, witness or journal) and is
  judged on the client log and the query, not by the checker.
- Host shared, load 30-60. Three runs per cell; ranges, not
  distributions.

## Partition matrix (TASK-0067)

Shipping path with witness and fence, txn client, 128 MiB guest, 1 vCPU,
seed 1, 3 runs per case, branch task-0067-partition on 5922eb8df117 plus its
uncommitted changes (the same code as the merge), shared dev host. Each
case declared its outcome in the manifest before the run. Cases where
the primary keeps authority are kept runs (FORMATS.md): the checker
judges them from the fault instead of INVALID no-kill. Times are from
the fault (fence-timing), ms, min..max over the runs.

| case | fault | declared (promoted / emitters / serving) | expected verdict | actual (3 runs) | fault -> detected | fault -> promoted (RARP) | fault -> next reply |
|---|---|---|---|---|---|---|---|
| partition-primary-killed | primary power pulled | standby / standby / standby | PASS | PASS x3 | 57-67 (silent) | 66-123 | 226-229 |
| partition-qemu-dies | primary QEMU SIGKILL, supervisor and links up | standby / standby / standby | PASS | PASS x3 | 204-233 (silent-bound) | 214-244 | 224-454 |
| fence-partition | replication link cut | standby / standby / standby | PASS | PASS x2 here, plus every gate | 60-61 | 70-77 | 222-228 |
| partition-client-cut | primary client link cut | none / none / none | FAIL reply-timeout | FAIL reply-timeout x3 | no detection | - | outage |
| fence-standby-killed | standby power pulled | none / none / none | FAIL reply-timeout | FAIL reply-timeout x3 | - | - | outage |
| fence-standby-killed-unprotected (plant) | as above, primary releases unshipped | none / none / none | FAIL outcome-mismatch | FAIL outcome-mismatch (emitters expected none observed primary) x3 | - | - | served, unprotected |
| fence-witness-unreachable | standby witness link, then replication link | none / none / none | FAIL reply-timeout | FAIL reply-timeout x3 | claim fails | - | outage |
| partition-witness-killed | witness process killed | none / primary / primary | PASS | PASS x3 | - | - | primary serves on |
| partition-primary-witness-cut | primary witness link cut | none / primary / primary | PASS | PASS x3 | - | - | primary serves on |
| partition-old-primary-returns | replication cut, then every old-primary link restored after the RARP | standby / standby / standby | PASS | PASS x3 (72 acks, about 60 after the heal) | 56-61 | 67-72 | 220-224 |

Findings:
- QEMU dying under a live supervisor is detected by the silent bound, not
  by the liveness query: the supervisor exits when its QMP socket breaks,
  heartbeats stop, the primary's kernel answers the probe, and the claim
  waits out the 200 ms bound. About 150 ms slower than a power pull. The
  "heartbeats go on" variant does not arise with today's supervisor
  (TASK-0133).
- A primary cut from its clients is an outage with no takeover: nothing
  watches the client path (heartbeats, acks and the probe all use the
  replication link). By design so far; TASK-0132.
- The fenced old primary, healed, emits nothing: its supervisor ended on
  the broken link, the standby acks nothing after detection, and its gate
  holds everything. Healing does not reach it through any release path.

## Network weather on the replication link (TASK-0128)

`just weather` (weather.rs): a schedule of netem steps on `primary-repl`,
both ends unless noted, applied mid-run on ack K (the first step the
fault, logged `weather primary-repl <label> after-ack K`). The link is
two netem bands as on shaped links: heartbeats and the ICMP probe in one
band without the rate, everything else in the other; loss, delay and
outages hit both. An outage is `loss 100%` then cleared, so weather never
lifts a fence. Shipping path with witness and fence, txn client, 128 MiB
guest, 1 vCPU, seed 1, 3 runs per scenario (burst: 8), branch
task-0128-weather on 51293183f1e6 plus its uncommitted changes (the merged code),
host load 14-66 during the runs. `-kill`: the steady condition starts
on ack 2 and the primary's power is pulled on ack K.

**Limit, stated plainly:** one kernel and one host CPU pool. Both QEMUs,
the switch and every netem queue share them. This tests the protocol's
timing and recovery logic under the conditions, not NIC, driver, switch
or two-kernel behaviour. TCP here runs over a sub-millisecond veth link,
which recovers losses far faster than a real WAN would.

### Declared vs actual

| scenario | netem | declared | actual |
|---|---|---|---|
| weather-rate-{10m,100m,1g,10g} | rate 10/100/1000/10000 mbit | PASS (ride-out) | PASS 3/3 each |
| weather-jitter | delay 2ms 2ms | PASS | PASS 3/3 |
| weather-loss-{0.1,1,5} | loss 0.1/1/5 % | PASS | PASS 3/3 each |
| weather-burst | loss gemodel 1% 30% 100% 0% | PASS | **not as declared, 8/8**: 6 needless failovers (FAIL outcome-mismatch x2, reply-not-via-promoted), 2 replication stalls (FAIL reply-timeout query-failed; INVALID query-too-early) |
| weather-reorder | delay 1ms reorder 25% 50% duplicate 1% | PASS | PASS 3/3 |
| weather-oneway-loss | loss 5 %, primary -> standby only | PASS | PASS 3/3 |
| weather-wan-loss | delay 25ms loss 1 % | PASS | PASS 3/3 |
| weather-outage-20 | down 20 ms | PASS (ride-out) | PASS 3/3 |
| weather-outage-{50,80,200,2000} | down 50/80/200/2000 ms | PASS (failover: promoted standby) | PASS 3/3 each |
| weather-flap | 10 x (down 30 ms, up 70 ms) | PASS (ride-out) | PASS 3/3 |
| weather-*-kill (13 conditions) | as above, primary killed on ack K | PASS | PASS 3/3 each (loss-1-kill: one run lost to a rig bug, fixed and rerun) |
| weather-wan-loss-kill-release-on-send | plant, delay 25ms loss 1 % | FAIL reply-timeout missing-id | as declared 3/3 (red; weather-wan-loss-kill green 3/3) |
| weather-loss-5-kill-release-on-send | plant, loss 5 % | FAIL missing-id (first declared) | **PASS 6/6: plant not caught**; journey.expected now says PASS, a blind spot (TASK-0149) |

### Impact

Ride-out rows: the window from the fault to the client's last ack (MB/s
and cuts/s follow the client's transaction rate, which the condition
slows). Failover rows (`-kill`, outages of 50 ms and more): from the
fault (the kill, or the outage's start) to the standby's RARP and to the
client's next reply. Ranges min..max over the runs; one value: within 5 %.

| scenario | runs | verdicts | MB/s | KB/cut | cuts/s | hold p50 ms | hold p99 ms | pause p50 ms | unreleased | fault -> promoted ms | fault -> next reply ms |
|---|---|---|---|---|---|---|---|---|---|---|---|
| weather-burst-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 64.900..74.000 | 216.900 |
| weather-burst | 8 | FAIL outcome-mismatch outcome-mismatch reply-not-via-promoted x6 / FAIL reply-timeout query-failed x1 / INVALID query-too-early x1 | - | - | - | - | - | - | - | - | - |
| weather-clear-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 68.500..72.900 | 218.900 |
| weather-clear | 3 | PASS x3 | 17.291..19.342 | 282.346 | 60.896..68.487 | 3.709..4.603 | 6.953..12.325 | 2.275..2.980 | 0 0 0 | - | - |
| weather-flap | 3 | PASS x3 | 9.121..10.260 | 277.564 | 32.862..36.157 | 3.763..4.689 | 666.874..1315.188 | 2.249..2.998 | 0 0 0 | - | - |
| weather-jitter-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 73.400..103.100 | 222.100..247.800 |
| weather-jitter | 3 | PASS x3 | 9.004..10.515 | 282.880 | 31.708..37.100 | 14.859..18.445 | 33.063..47.438 | 2.316..2.782 | 0 0 0 | - | - |
| weather-loss-0.1-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 67.100..87.900 | 219.100 |
| weather-loss-0.1 | 3 | PASS x3 | 15.681..18.467 | 279.382 | 56.128..65.375 | 4.457..5.836 | 6.051..14.725 | 2.743..3.574 | 0 0 0 | - | - |
| weather-loss-1-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 60.900..74.300 | 218.500 |
| weather-loss-1 | 3 | PASS x3 | 14.829..18.897 | 281.304 | 52.715..66.730 | 4.117..4.913 | 5.780..219.200 | 2.448..3.024 | 0 0 0 | - | - |
| weather-loss-5-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 67.900..75.100 | 274.700..352.700 |
| weather-loss-5-kill-release-on-send | 3 | PASS x3 | - | - | - | - | - | - | - | 70.100..74.100 | 224.100..346.400 |
| weather-loss-5 | 3 | PASS x3 | 5.991..7.256 | 278.443 | 21.222..26.061 | 4.144..4.677 | 225.062..790.106 | 2.270..2.475 | 0 0 0 | - | - |
| weather-oneway-loss-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 67.100..75.100 | 223.600..256.300 |
| weather-oneway-loss | 3 | PASS x3 | 12.204..18.964 | 278.718 | 43.006..68.040 | 3.750..4.864 | 8.758..220.687 | 2.280..2.995 | 0 0 0 | - | - |
| weather-outage-2000 | 3 | PASS x3 | - | - | - | - | - | - | - | 56.000..68.600 | 215.200 |
| weather-outage-200 | 3 | PASS x3 | - | - | - | - | - | - | - | 62.100..67.300 | 218.500 |
| weather-outage-20 | 3 | PASS x3 | 15.138..16.403 | 280.976 | 53.877..58.309 | 3.849..5.146 | 52.172 | 2.377..3.290 | 0 0 0 | - | - |
| weather-outage-50 | 3 | PASS x3 | - | - | - | - | - | - | - | 60.600..65.500 | 217.100 |
| weather-outage-80 | 3 | PASS x3 | - | - | - | - | - | - | - | 63.100 | 214.600 |
| weather-rate-100m-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 71.400..84.000 | 237.700 |
| weather-rate-100m | 3 | PASS x3 | 7.278 | 281.532 | 25.616 | 26.386 | 34.162..38.089 | 2.275..2.944 | 0 0 0 | - | - |
| weather-rate-10g-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 69.600..97.000 | 219.200 |
| weather-rate-10g | 3 | PASS x3 | 14.455..19.145 | 282.017 | 51.071..67.886 | 3.935..5.454 | 5.631..25.252 | 2.330..3.498 | 0 0 0 | - | - |
| weather-rate-10m-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 66.200..74.700 | 609.600..650.100 |
| weather-rate-10m | 3 | PASS x3 | 1.160 | 285.533 | 3.996 | 229.520 | 433.443..637.637 | 2.293..3.129 | 0 0 0 | - | - |
| weather-rate-1g-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 69.300..76.500 | 225.900 |
| weather-rate-1g | 3 | PASS x3 | 15.845..17.145 | 279.597 | 56.671..60.767 | 5.695..6.674 | 9.440..12.242 | 2.149..2.915 | 0 0 0 | - | - |
| weather-reorder-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 72.600..88.200 | 221.600 |
| weather-reorder | 3 | PASS x3 | 16.487 | 281.731 | 58.017..61.123 | 5.584..6.247 | 8.760..14.480 | 2.188..2.609 | 0 0 0 | - | - |
| weather-wan-loss-kill | 3 | PASS x3 | - | - | - | - | - | - | - | 65.700..69.800 | 254.900 |
| weather-wan-loss-kill-release-on-send | 3 | FAIL reply-timeout missing-id x3 | - | - | - | - | - | - | - | 67.700..73.500 | - |
| weather-wan-loss | 3 | PASS x3 | 2.527..3.478 | 284.170 | 8.861..12.240 | 54.610..104.172 | 259.363..560.796 | 2.339..2.583 | 0 0 0 | - | - |

Findings:
- **Clear-link baseline:** 17-19 MB/s at 61-68 cuts/s, 282 KB per cut,
  hold p50 3.7-4.6 ms, p99 7-12 ms, pause p50 2.3-3.0 ms; kill -> promoted
  68-73 ms, kill -> next reply 219 ms (the client's 200 ms RTO floor).
- **Rate:** 1 and 10 Gbit cost nothing measurable. 100 Mbit: hold p50
  26 ms (a 282 KB batch takes 23 ms on the wire), txn rate down 2.5x.
  10 Mbit: hold p50 230 ms, p99 430-640, 4 cuts/s, and kill -> next reply
  610-650 ms: the client's RTO had backed off behind the long holds.
  Bytes per cut stay 280 KB: the cut does not shrink with the link.
- **Loss:** p50 hold is unchanged up to 5 %; the tail is not: p99 up to
  219 ms at 1 % and 225-790 ms at 5 % (a lost tail segment waits for the
  TCP retransmission timer). Failover under loss is unchanged (kill ->
  promoted 61-88 ms), except kill -> next reply 275-353 ms at 5 % (the
  client's own retransmits). One-way loss behaves like loss.
- **Outages:** 20 ms is ridden out (p99 hold 52 ms). From 50 ms on the
  standby fails over every time, 56-69 ms after the outage starts,
  whatever its length: the detector times out 40-50 ms in and its probe
  crosses the dead link. Safe (fenced first) but needless for a 50-80 ms
  blip, and on this rig that is the whole cost of a short outage.
- **Flapping** (30 ms down every 100 ms) is ridden out, but p99 hold is
  0.7-1.3 s: retransmission backoff on the replication stream across
  repeated outages.
- **Burst loss is the pathological case (TASK-0148, hyp H-7675c370,
  H-d7cfb9fa).** 0 of 8 runs rode it out. 6 of 8 failed over a live
  primary 1.5-8.6 s in: a burst of 5 or more heartbeats in their band
  (P = 0.7^4, about 24 % of bursts) makes the 50 ms gap, and the one ICMP
  probe goes over the same link and band, so the same burst eats it.
  Each was fenced before the standby's RARP, with no missing ID and no
  two emitters: needless but safe. 2 of 8 instead stalled the
  replication stream for 10 s or more while heartbeats and probes got
  through; the standby refused its claims on answered probes, the
  primary held its output, and the client timed out with nobody taking
  over. The second is an availability gap: nothing watches replication
  progress.
- **The release-on-send plant (TASK-0149, hyp H-df235dc7).** Under 5 %
  loss alone it went uncaught in 6 of 6 runs. TCP on this link recovers
  a loss in 1-5 ms (batch ship -> ack about 1.3 ms median), and the kill
  on client ack K lands 2-10 ms after the ack, by which time the batch
  has committed. With 25 ms each way it is caught 6 of 6. The plant
  needs a link whose flight time exceeds the rig's reaction, or a kill
  trigger on the gate's release.

## Replication stall: the retransmission timer, and the held-egress waterlevel (TASK-0148)

Scope (owner, 2026-12-15): the stall of the replication stream while
heartbeats get through (failure mode 2 of weather-burst), at its root
cause, plus the waterlevel. The needless failovers of one burst eating
heartbeats and probe are TASK-0150. What a stall should end in
(unprotected with the witness's grant) is TASK-0136.

**Root cause, from the socket.** `weather-burst-data` puts the burst
loss of weather-burst (gemodel 1 % 30 % 100 % 0 %) on the data band
only, so heartbeats and the probe always pass. On the old settings 3 of
8 runs stalled for good: one batch unacked for 15.5-15.7 s, the client
timed out, and nobody claimed. The other 5 recovered after stalls of
1.5-6.3 s. `TCP_INFO` of the primary's replication socket in a stall
(`queue.log`): rto 402, 804, 1608, 3216, 6432, 12864 ms, backoff and
retransmits 1..6 in step. The head segment was retransmitted 6 times
and every copy was lost. While stalled, the data band carries only
those retransmissions, and netem's Gilbert-Elliott chain advances per
packet (it stays bad with 70 % per packet), so the burst outlives the
backoff (TASK-0153: partly a model artefact).

**Fix.** Both ends of the replication socket set `TCP_RTO_MIN_US`,
`TCP_RTO_MAX_MS` 1000 (the kernel's smallest) and
`TCP_THIN_LINEAR_TIMEOUTS` (`tcpopt.rs`). No `TCP_USER_TIMEOUT`: a stall
never ends the connection, and so never changes a role. Floor tried at
10 ms and at 50 ms (kept):

| case | runs | old (200 ms floor, 120 s cap) | floor 10 ms | floor 50 ms (kept) |
|---|---|---|---|---|
| weather-burst-data | 8 | PASS 5, FAIL reply-timeout 3 (stalls 15.5-15.7 s); max unacked 1.5-15.7 s | PASS 8; max unacked 0.17-8.6 s | PASS 6, FAIL reply-timeout 2 (10.9, 15.5 s); max unacked 0.19-15.5 s |
| weather-burst (both bands) | 8 | PASS 3, needless failover 4, INVALID 1 | PASS 6, needless failover 2 | not rerun |
| weather-flap, hold p99 ms | 3 | 466-1290 | 54 | 170 |
| weather-outage-20, hold p99 ms | 3 | 52-92 | 17-22 | not rerun |
| weather-loss-5, hold p99 ms | 3 | 222-460 (interleaved: 272-438) | 103-482 (interleaved: 48-182) | 165-395 |
| weather-clear, hold p99 ms | 3 | 15-23 (interleaved: 5.7-9.9) | interleaved: 5.6-44.5, 4 and 8 retransmissions in two runs | 6.5-11.1 |
| weather-clear-kill, kill -> promoted ms | 3 | 71-84 (interleaved: 72.9) | interleaved: 66.8-76.1 | interleaved at load ~100: 73.4-98.6 (old: 80.7-438.8) |
| weather-outage-50 / -2000, fault -> promoted ms | 3 | 56-92 / 60-74 | 59-77 / 63-98 | not rerun |

"Interleaved": old and new binaries alternated run by run, so both saw
the same host load. Host load was 14-80 over these runs (about 75 during
the 10 ms batch), which is why the clear rows of the separate batches
differ.

Reading notes.

- **The 200 ms floor and the doubling were the stall.** With the cap at
  1 s, a stall costs about one second per lost retransmission instead of
  doubling. Flapping (30 ms outages every 100 ms) falls from 0.5-1.3 s
  tails to 54-170 ms.
- **10 ms vs 50 ms floor.** At 10 ms the clear link retransmitted
  spuriously (4 and 8 per run) and its hold p99 rose to 36-44 ms in 2 of
  3 runs. 50 ms stays above the peer's delayed-ack timer (40 ms at
  least): 0 retransmissions in 2 of 3 clear runs, p99 back at 6.5-11 ms.
  It costs flap p99 (170 against 54 ms). burst-data 8/8 against 6/8 rides
  out: the two FAILs at 50 ms were 11-15 retransmissions lost in a row at
  the 1 s cap, which the per-packet model allows at any floor. With 8
  runs per cell this does not tell the floors apart.
- **What stays.** Stalls of up to 15 s remain under this burst model:
  the kernel will not cap a single retransmission below 1 s, and after
  repeated stalls the estimated RTO itself sits at the cap (rto 1000 ms
  at backoff 0). Whether time-bounded real bursts recover in
  milliseconds is TASK-0153's question. Ending a stall is TASK-0136's.
- **Mode 1 unchanged in kind.** weather-burst still fails over a live
  primary (2 of 8 at the 10 ms floor, 4 of 8 before). That is TASK-0150.

**Waterlevel.** The supervisor samples `x-bennu-queue` every 20 ms on a
monitor of its own (`queue.log`, `waterlevel.rs`): held bytes and
frames, tail drops, the filling and released epochs, `unacked-ms` (age
of the batch in flight) and the socket's `TCP_INFO`. `weather-report`
adds a per-run table; the oldest held frame's age comes from the gate
evidence (emitter -> switch, or -> the end of the capture for a frame
still held). Per-run rows: `bennu-rig weather-report <run dirs>`. Over all
of the runs above:

- **Tail drop (4 MiB) was never hit:** dropped-packets 0 in every run.
  The queue peaked at 0.1-5 KB and 1-21 frames. The rig's txn client is
  synchronous, one transaction in flight, so a stalled guest emits a
  handful of frames (the reply and TCP retransmits of it) and then
  waits. A guest that streams output would fill it; none of these runs
  does.
- **Oldest held frame age and `unacked-ms` move together** but are not
  the same: in the stalled runs they agree to within 0.1-1.2 s. A frame
  of the filling epoch also waits for its own batch after the stalled
  one, and a run that ends in a stall stops the capture before the
  last sample. With this client a frame is held whenever a batch is
  unacked, except for a background batch while the guest is silent:
  `unacked-ms` counts it, frame age does not. Both are
  plain stats in `queue.log`. A trigger on them is TASK-0136's choice.
  Frame age measures the user-visible damage, and ack progress also
  sees a standby falling behind a silent guest.
- **Catch-up batch** (the batch cut after the longest ship -> ack):
  210-380 KB against 250-290 KB per cut on a clear link. A stall does not
  grow the next batch much, because the guest's work waits on the same
  synchronous client.

## Weather in time, not packets; steps stamped where they take effect (TASK-0153)

**Steps.** A weather step is now one netlink datagram per veth end, both
netem bands in it, on sockets opened once per run in the node's and the
switch's namespace (`netem.rs`, `Rig::weather`), instead of two spawned
`tc` batches (13-73 ms each on a loaded host). The kernel applies a qdisc
change inside `send`, so a step took effect between the two stamps of
its `weather-step <label> before-t B after-t A` rig note.
`weather-report` adds a step table. Over the runs below (host load
46-105): 500 steps, slowest apply 0.46 ms, none over 5 ms.

**Time-clocked bursts.** `weather-burst-t`: seeded outages of the whole
replication link, both bands and both ends in one step, 1-40 ms each
(uniform), the gap from one's end to the next one's start exponential
with mean 180 ms (about one burst per 200 ms), for 6 s; the client runs
400 transactions past the fault. Declared a ride-out before the runs.
Seeds 1-8 (one schedule each), probe still the confirm step (this is
master before TASK-0150).

| scenario | runs | verdicts | outage ms (measured) | hold p99 ms (ride-outs) | longest ship -> ack ms |
|---|---|---|---|---|---|
| weather-outage-20 | 3 | PASS x3 (ride-out) | 20.0-20.2 | 8.4-17.3 | 97-99 |
| weather-outage-50 | 3 | PASS x3 (declared failover; fault -> promoted 67.8-72.5) | 50.0-50.2 | - | - |
| weather-burst (gemodel, both bands) | 8 | needless failover x5, PASS x3 | - | 146-4465 | 9.7-4681 |
| weather-burst-t (time, both bands) | 8 | needless failover x5, PASS x3 | 0.4-40.1 (240 bursts) | 111-166 | 97-372 |

Every one of the 5 burst-t failovers was two bursts 1-5 ms apart: the
link silent for 50-70 ms with no heartbeat between (one every 10 ms),
the standby's timeout passed, and its probe fell into the second burst.
No single burst of up to 40.1 ms led to a claim (240 bursts). The
exponential gap is below 10 ms for about 5 % of bursts, so a 6 s run
has one or two such pairs.

**What this answers (TASK-0148 / TASK-0150).**

- **Failure mode 1 (needless failover) is real, not a model artefact.**
  It needs a silence of the replication link of about 50 ms, and two
  short bursts close together make one as surely as a single 50 ms
  outage does (outage-50: 3 of 3 fail over, 50.0-50.2 ms measured). The
  per-packet model inflates how often it happens, not whether. The
  confirm step on the same link cannot tell such a silence from a dead
  primary: that is TASK-0150 (the witness on a path of its own).
- **Failure mode 2 (multi-second replication stalls) is the model.**
  Under time-clocked bursts the longest batch ship -> ack was 372 ms in
  8 runs; under gemodel in the same batch it reached 1.7 s in three runs
  and 4.7 s in one, with heartbeats getting through. A stalled stream's
  only packets are retransmissions, one per RTO, and the per-packet
  chain stays bad across them; a burst bounded in time ends whatever the
  backoff.
- **The 20/50 boundary.** With steps accurate to 0.2 ms: 20 ms rides
  out (3/3), 50 ms fails over (3/3), and no burst of up to 40 ms alone
  failed over in 240. The boundary is the 50 ms timeout less the
  heartbeat phase (0-10 ms) as stated; outage-50 r1's earlier ride-out
  (TASK-0148) was the old step timing (42 ms logged).

Limits: one kernel, 8 runs per burst cell, one burst model (uniform
lengths, exponential gaps); a real link's bursts may cluster more or
less than this.

## The witness as second detector (TASK-0150)

PRD decision 15. The supervisor sends its heartbeats to the witness as
well, from a second thread and socket; the witness keeps when it last
knew each node alive (arrival minus the QEMU stall a heartbeat reports)
and grants a non-holder only after 50 ms of its own silence
(`witness::decide`). The standby claims while it still applies; a refusal
carries the age and leaves it applying. The ICMP probe stays in front of
the witness (see "Without the probe" below). A partition now cuts the
primary's replication and witness links together; a replication cut or
outage alone is ridden out. Shipping path, txn client, 128 MiB, seeds 1-3
(burst-t 1-8), host load 33-56 for the table below.

| scenario | runs | verdicts | witness | fault -> promoted ms |
|---|---|---|---|---|
| weather-burst-t (time-clocked bursts, 6 s) | 8 | PASS x8 (TASK-0153 master: needless failover x5) | 2 refusals, holder heard 1.7, 2.1 ms before; no grant | - |
| weather-burst (gemodel) / burst-data | 1 / 1 | PASS / PASS | no claim reached it | - |
| weather-outage-50 / -80 / -200 / -2000 | 1 / 3 / 1 / 1 | PASS (ride-out; was a declared failover) | 1 / 1 / 3 / 39 refusals, ages 0.1-6.4 ms | - |
| weather-outage-80-grant-on-claim (plant) | 3 | FAIL outcome-mismatch x3, as declared | granted on the claim alone | - |
| weather-burst-t-grant-on-claim (plant) | 3 | FAIL x2 as declared, PASS x1 (seed 1 never claims) | granted on the claim alone | - |
| pocj-refused-isolate (100 ms replication outage, then isolate) | 3 | PASS | 1-2 refusals before the fault; the standby committed batches after them and promoted one of them | - |
| partition-primary-witness-cut / -witness-killed | 3 / 3 | PASS (primary serves on) | no grant | - |
| partition-qemu-dies | 3 | PASS | granted (heartbeats stopped; probe answered 3 times first) | - |
| fence-partition (replication + witness links cut, client up) | 3 | PASS (fenced failover) | granted | 76.8-81.4 |
| partition-primary-killed | 3 | PASS | granted | 75.1-82.1 |
| weather-clear-kill | 3 | PASS | granted | 76.2-79.2 (master, interleaved: 76.0-85.4) |
| weather-*-kill, 12 more conditions | 1 each | PASS x12 | granted | 70.6-124.0 |
| fence-freeze-supervisor / -qemu | 1 / 1 | PASS (silent-bound 250 ms; qemu-stalled) | granted | - |

Reading notes.

- **The burst failovers are gone where the witness hears the primary.**
  A standby timeout during bursts on the replication link now ends in a
  refusal (the witness heard the primary 0.1-6.4 ms before), and the
  standby keeps acking. The outage cases flip from failover to ride-out:
  a 2 s replication outage costs the client 2 s of held output, not a
  failover (TASK-0136 decides what a long stall should end in).
- **Kill -> promoted is unchanged.** On a dead primary the probe still
  waits out its 10 ms and the witness, silent too, fences and grants at
  60-75 ms (master: 71-75). The promotion's prepare (redo, ROM blocks,
  device load) now follows the grant instead of overlapping the claim:
  grant -> cont 6-24 ms against 4-9 ms. Net: within the interleaved
  master range.
- **Without the probe** (an earlier version of this task, same runs on
  the same host): needless failover in 1 of 3 partition-primary-witness-
  cut runs at load ~85. The supervisor's two heartbeat threads stalled
  together (sent gaps of 30-52 ms, some blocked rather than waiting for
  a CPU), the standby timed out, and a witness that cannot hear the
  primary refuses nothing. With the probe in front, the primary's kernel
  answers such a stall. In a burst-t run without the probe the witness
  refused with the holder heard 49.6 ms before: its own sender had
  stalled almost as long. Two senders in one process share the process's
  fate (TASK-0110).
- **A teardown race the probe had hidden.** A kept run killed the
  supervisor while the standby still watched; without an answered probe
  the standby claimed and the witness, hearing nothing, fenced the
  primary 0.5-1.3 s after the run (6 of 8 burst-t runs, one judged
  INVALID). The journey now ends the standby's receiver first.

## Run-unprotected: the primary serves on as sole holder (TASK-0136)

PRD decision 15. A batch unacked for `--unprotected-after` (default
1000 ms) makes the supervisor claim the next term carrying its own; the
witness grants the holder without a fence; the supervisor opens the gate
(`filter-bennu` switched off releases everything held) and serves on
unprotected. The stale standby's next claim is refused stale-term and it
ends non-zero. Shipping path, txn client, 128 MiB, seeds 1-3, one run
each, master `b325711` (before) against the branch (after), alternated
by scenario on one host.

| scenario | before: verdict, fault -> next reply | after: verdict, fault -> next reply | after: fault -> unprotected | protected at end |
|---|---|---|---|---|
| weather-outage-200 | PASS x3, 423-428 ms | PASS x3, 424-431 ms | never | yes |
| weather-outage-2000 | PASS x3, 2699-2729 ms (held) | PASS x3, 1043-1086 ms | 1037-1081 ms | no (term 2) |
| weather-outage-2000-never | - | PASS x3, 2706-2726 ms (held, as before) | never | yes |
| partition-repl-cut (replication link cut for good) | no such case; the primary held until the link returned: an outage | PASS x3, 1037-1061 ms | 1036-1061 ms | no |
| fence-standby-killed | FAIL reply-timeout x3 (declared outage) | PASS x3, 1014-1060 ms | 1014-1060 ms | no |
| weather-data-down-kill (stale standby, primary killed) | - | FAIL reply-timeout x3, as declared; standby refused stale-term 68-78 ms after the kill, exit 1, never promoted | - | - |
| weather-data-down-kill-adopt-term (plant) | - | FAIL reply-timeout outcome-mismatch x2 x3, as declared; 10-19 acknowledged IDs missing on the promoted stale standby | - | - |
| fence-standby-killed-unprotected (plant: release without the grant) | FAIL outcome-mismatch | PASS (outcome holds); the rig's sole check names 124 frames before the grant (1 run) | - | - |
| fence-witness-unreachable (both witness links cut) | FAIL reply-timeout | FAIL reply-timeout (1 run): sole-failed, held | never | yes |

Reading notes.

- **Unprotected costs the bound plus one claim.** fault -> unprotected is
  the 1000 ms bound plus 14-81 ms (the batch was handed to the socket
  shortly before the fault, the claim's round trip, the queue switch).
  The next reply follows within 0-6 ms of the grant.
- **The stale standby ends promptly.** In outage-2000 it was already
  claiming (refused holder-heard) and its next claim, 11-35 ms after the
  grant, was refused stale-term. In data-down-kill heartbeats passed, so
  it waited until the primary's kill and was refused 68-78 ms after it,
  by a witness restarted in between (lease term 2 holder primary,
  restored from its state file).
- **Seeded witness-link blips can block the sole claim.** The journey
  schedule cuts and restores witness links on acks; a cut still open
  when the data band went down left the primary unable to reach the
  witness, and its restore waited for acks that never came: the primary
  held for good (as designed for an unreachable witness). The
  data-down-kill case clears the drawn faults; any other case whose
  outage overlaps a drawn witness cut would show the same.
- **Trigger: batch-ack age, not frame age.** See PRD decision 15
  "Built: run-unprotected".

Limits: one run per seed, one host; PoC-G (`--inflight` above 1) never
goes sole; re-protection after going sole is TASK-0134/TASK-0138.

## Kept runs declare whether protection survived (TASK-0154)

Every fence, partition and weather journey's manifest now carries
`expect protected yes|no`; the rig logs the witness's lease (`lease
<term> <holder>`, read from its state file) after the witness started
and after the client ended, and the checker calls a run protected when
the term did not change. Same setup as above, seeds 1-3.

| scenario | declared | runs | verdicts | lease terms (start -> end) |
|---|---|---|---|---|
| weather-outage-50 / -80 / -200 | ride-out, protected yes | 3 / 3 / 3 | PASS x9 | 1 -> 1 |
| weather-outage-2000 | primary serves, protected no | 3 | PASS x3 | 1 -> 2 |
| fence-standby-killed | primary serves, protected no | 3 | PASS x3 | 1 -> 2 |
| weather-burst-data | ride-out, protected yes | 3 | PASS x2, FAIL outcome-mismatch x1 ("protected expected yes observed no") | 1 -> 1, 1 -> 2 |

The burst-data mismatch is the point of the field: under the per-packet
gemodel burst one batch waited 1011 ms (seed 3), the primary went sole,
and before this task the run passed as a ride-out. Kept declared `yes`
and filed on TASK-0156 (bad-but-alive links flipping to unprotected).
Fixtures: a run that went sole, declared `yes` (FAIL outcome-mismatch)
and `no` (PASS), and a declaration without lease lines (INVALID
no-capture-evidence).

## Re-seed of a QEMU that already cut (TASK-0134)

`just reprotect` (the re-seed oracles; `poc-c-reseed-*`, 128 MiB, walking
writer, cross-check on): the primary QEMU protects a first standby for 3
periodic cuts (live seed 2), that supervisor ends, the standby QEMU,
receiver and RAM file are replaced by fresh ones, and a new supervisor on
the same primary QEMU seeds the new standby; the RAM oracle compares at its
first cut. 3 runs per case, branch task-0134-reseed, host load 38-67.

| case | outcome (3 runs) | differing pages | re-seed |
|---|---|---|---|
| poc-c-reseed-oracle | equal x3 | 0 | restart 191-218 us; pass 1: 32768 dirty, 5592-5788 non-zero pages sent (22.9-23.8 MB); pass 2: 130-147; first cut (epoch 4, parent 0): 94-109 |
| poc-c-reseed-skip-pass (plant) | names-skipped-pass x3 | 99-145, all in the skipped pass | as above, pass 2 cleared and never sent |
| poc-c-reseed-no-restart (plant) | names-unseeded-pages x3 | 4511-4822, all zero on the new standby | no restart, stopped seed cut |

Reading notes.

- **The restart is cheap and the first cut carries the rest.** Marking
  every page dirty costs about 0.2 ms; pass 1 then sees all 32768 pages
  (the old session had cleared them), sends the non-zero ones, and the
  first cut ships only what pass 2 left, as for a fresh QEMU.
- **The queue's epochs go on.** The first session closed epochs 1-3; the
  new supervisor's gate adopts the filling epoch 4 from `x-bennu-queue`,
  and its first batch is epoch 4 with parent 0, which a fresh receiver
  takes (it wants parent = held generation, epoch above it). The gate
  oracle, which wants epochs from 1, does not judge these runs.
- **Without the restart** QEMU refuses a seed pass (blocks shipped), so the
  plant seeds with a stopped first cut, which carries only what was dirty
  since the first session's last cut; the oracle finds thousands of pages
  the standby holds as zero, and the cross-check names them too. Loading
  the device state on that standby can kill QEMU (virtio rings read from
  zero pages), so the plant skips the ROM-block check.

## Re-protection by the nodes (TASK-0138, TASK-0093, TASK-0143)

`just reprotect` (fence journeys, shipping path, txn client, 128 MiB, stopped
seed cut, seeds 1-3, host load 7-30, branch task-0138-reprotect). No rig
promotion anywhere: the rig pulls power, cuts links and starts nodes; the
supervisor re-seeds whatever standby answers its hello; the final failover is
the standby's detector and the witness's grant, judged by the checker, and
the gate oracle judges every session against its own standby's acks.

- `reprotect-cycles`: three times, the standby's power is pulled (on acks 12,
  ~118, ~224), the primary goes sole holder of the next term, the standby
  node comes back (links up, fresh resident QEMU on an all-zero RAM file, a
  receiver with `--term lease`), the supervisor's next try (every 1 s) seeds
  it; then the primary's power is pulled on ack 400 and the third re-seeded
  standby is promoted under term 5.
- `reprotect-witness-return`: one cycle where the standby is cut off, not
  lost: both witness links, then the replication link; standby claims fail,
  the primary holds (sole-failed); 1.5 s later the witness returns (the
  primary's link 200 ms first), the primary is granted term 2, the standby's
  claim is refused stale-term and it exits 3 (`resync-needed`, never
  granted); the replication link returns, a fresh standby is re-seeded; then
  the failover.
- `reprotect-stale-hello` (plant, TASK-0143 AC 1): the supervisor's
  re-protection hello carries term 1; the new standby (term 2 from the lease)
  answers `hello-refused stale-term sender 1, receiver 2`, exits 1, RAM file
  all zero. 3 of 3.

Repeated cycles (ms, per cycle; `reprotect` file of each run):

| run | cycle | kill -> unprotected | node back -> receiver listening | listening -> reprotected | kill -> reprotected | supervisor: unprotected -> first cut released |
|---|---|---|---|---|---|---|
| cycles s1 | 1 / 2 / 3 | 1010 / 1046 / 1038 | 735 / 650 / 711 | 425 / 466 / 452 | 2171 / 2163 / 2203 | 1157 / 1114 / 1162 |
| cycles s2 | 1 / 2 / 3 | 1024 / 1044 / 1025 | 588 / 594 / 585 | 548 / 513 / 527 | 2162 / 2153 / 2138 | 1135 / 1106 / 1111 |
| cycles s3 | 1 / 2 / 3 | 1058 / 1047 / 1043 | 583 / 583 / 582 | 556 / 550 / 557 | 2198 / 2181 / 2183 | 1138 / 1131 / 1137 |
| witness-return s1-s3 | 1 | 5043, 5096, 5066 (cut -> sole: witness down 1.5 s, a sole claim's 2 s connect timeout) | 750, 583, 734 | 243, 384, 280 | 6263, 6224, 6299 | 1216, 1125, 1228 |

Final failover onto the last re-seeded standby, all 6 runs: checker PASS,
gate oracle PASS (cycles: 416-440 acks, 424 frames emitted, every one at the
switch, none early), fault -> promoted (RARP) 72-88 ms, fault -> next reply
256-285 ms (the client's retransmit, no journal on this path).

Reading notes.

- **Time to re-protection is the bound, the node's start and the retry.**
  Kill -> unprotected is `--unprotected-after` (1 s) plus the claim. The
  node's start (QEMU and a receiver that first asks the witness's lease)
  takes 0.58-0.75 s; the supervisor's next try comes up to 1 s later
  (0.24-0.56 s here, by phase), and the seed and first cut take about 0.1 s
  at 128 MiB (22.7 MB, stopped seed cut: 5395 non-zero pages). Kill ->
  re-protected 2.14-2.20 s; the primary served unprotected for 1.11-1.16 s
  of it. A shorter `--reprotect-ms` trades connect attempts for up to that
  much less; a node that signals readiness would remove the phase wait.
- **x-bennu-restart costs 0.2-0.35 ms** per session (1.0-1.3 ms for the
  first, which starts tracking).
- **Sessions in the gate log.** Each re-protection is `open` then `hold`;
  the epoch in flight at the sole grant (never acked) is let out by the
  open, the epoch filling at the hold is the new standby's first batch
  (parent 0), and its frames from before the hold are unprotected. The
  oracle takes the acks from every standby's receiver log.
- **The cut-off standby ends promptly once the witness answers.** In
  witness-return its claim after the witness came back was refused
  stale-term (lease 2 held by the primary): `resync-needed`, exit 3. A
  standby whose stream ended while heartbeats still pass asks the lease
  every 250 ms (TASK-0093); not exercised by these runs (their heartbeats
  and stream share the cut link).

Limits: local rig, one host, 128 MiB, 3 runs; the standby node's restart is
done by the rig (a node agent restarting a receiver on exit 3 is not built);
re-protection after a failover (the promoted standby re-seeding the old
primary's node) is not built: the promoted node has no supervisor; one batch
in flight only (PoC-G never goes sole). Since TASK-0137 both nodes are node
agents (`bennu-rig node`): the rig only powers the standby node off and on,
and a receiver ending on exit 3 is replaced by its own node agent.

## Re-protection after a failover (TASK-0138)

`just reprotect` (`failover-cycles`, `failover-cycles-ignore-lease`; 128 MiB,
txn client, stopped seed cut, seeds 1-3, host load 50-100 from other work,
branch task-0138-failover). Both nodes are node agents (`bennu-rig node`);
the rig only pulls power, lifts the fence and powers a node on. A round: a
fresh client connection, the primary's power pulled on its ack 30 (QEMU
frozen, `kill`, links cut), the standby's detector and the witness's grant
promote the standby, whose node agent starts a supervisor `--start sole`
under the granted term; the client ends on its connection; the promoted
node is queried. Then the rig lifts the fence of the old node once the
witness's lease names the other node and powers it on from its own config;
it reads the lease, comes up as a standby, and the new primary seeds it.
Three rounds: primary -> standby -> primary -> standby, each round its own
checker run (`failover-<k>/`), and after the third the old node returns too.

| seed | round | killed | term | kill -> promoted (query-status) | node back -> listening | listening -> reprotected | promoted -> reprotected | new primary unprotected (sole start -> first released cut) | checker | kill -> next reply |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 1 / 2 / 3 | primary / standby / primary | 2 / 3 / 4 | 77 / 78 / 70 ms | 602 / 608 / 664 ms | 1126 / 1133 / 810 ms | 2185 / 2194 / 2187 ms | 2170 / 2171 / 2172 ms | PASS x3 | 220 / 217 / 220 ms |
| 2 | 1 / 2 / 3 | primary / standby / primary | 2 / 3 / 4 | 95 / 76 / 75 ms | 612 / 659 / 612 ms | 1131 / 961 / 1185 ms | 2187 / 2198 / 2256 ms | 2177 / 2173 / 2234 ms | PASS x3 | 215 / 213 / 217 ms |
| 3 | 1 / 2 / 3 | primary / standby / primary | 2 / 3 / 4 | 69 / 70 / 77 ms | 637 / 618 / 603 ms | 1093 / 1120 / 1151 ms | 2196 / 2202 / 2220 ms | 2171 / 2183 / 2196 ms | PASS x3 | 214 / 212 / 218 ms |

Each promoted node also held every ID an earlier round's client saw
acknowledged; the last return showed no running standby and no second
emitter; the rig sent no node a promotion command.

Reading notes.

- **Time to re-protection after a failover is about 2.2 s at 128 MiB,** with
  the old node powered on at once: the node's start (QEMU, lease, receiver)
  0.6-0.66 s, then up to the supervisor's next try (`--reprotect-ms` 1 s,
  phase from its sole start) and the seed, 0.8-1.2 s. The new primary is
  unprotected from its sole start to the first cut the returned standby
  acknowledged: 2.17-2.26 s. In a deployment the node's return is whenever
  the host comes back; only the last two terms are the system's.
- **Planted, the returning node starts as primary against the lease** (its
  first role only): its QEMU is seen running before the next kill, and that
  round's checker says FAIL `promoted-before-kill primary query-status`, 3 of
  3. The defences also show: its gate was added holding (the lease names the
  other node), its supervisor was refused by the lease (exit 4, lost-lease)
  and the node came back as a standby and was re-protected.
- **Found by the plant:** a supervisor refused before it opened its log left
  its gate log behind, and the node's next primary role (the real promotion,
  later) picked the same directory, failed on the gate log and killed the
  just-promoted QEMU. A role now takes a directory holding none of its files.

Limits: local rig, one host, 128 MiB, 3 runs; the rig lifts the fence (on the
witness's lease); the round windows judge everything from each round's start
(after the previous query) to its query, nothing before the first; one batch
in flight only.

## Hold outside the pause, per frame; the standby's commit in memory (TASK-0146, TASK-0170)

`bennu-rig hold-split DIR...` splits every held frame's hold (tap ->
switch) over the stages of the cycle that released it, from stamps the
runs already write (supervisor epoch records, the standby's `committed`
line, the frame captures); each stage counts from the frame's emission
on, so a frame's stages add up to its hold. Eval cells take `-clear`:
the replication link without the schedule's drawn delay (seeds 1-3
draw 1.0-1.3 ms each way, which is the whole "to standby" and "ack
back" of a plain `eval-fused-*` run, about 2.6 ms of its hold).

Runs: `eval-fused-{txn,kv,writer}-clear`, seeds 1..3, old and new
binaries interleaved per seed and cell (a scratch A/B loop over
`bennu-rig scenario`), rig b495d30 plus the split (before) against the
memory commit (after), qemu dad9e740b3e9. Host load 8-24 (1 min), 48
CPUs, shared.

**The split, before** (frames of the 3 runs pooled, ms; txn 447 frames):

| stage | txn p50 | txn p99 | kv p50 | writer p50 |
|---|---|---|---|---|
| hold | 3.40 | 10.92 | 3.87 | 14.48 |
| behind the previous cycle | 0 | 0 | 0 | 0 |
| event (held -> trigger read) | 0.18 | 0.27 | 0.19 | 0.20 |
| trigger -> cut sent | 0.06 | 0.10 | 0.06 | 0.06 |
| pause (cut sent -> reply read) | 2.03 | 9.45 | 2.26 | 5.26 |
| seal (read file, delta, CRC) | 0.24 | 0.34 | 0.32 | 2.15 |
| send (written to the socket) | 0.24 | 0.38 | 0.32 | 3.03 |
| to standby (payload read) | 0.02 | 0.07 | 0.01 | 0.02 |
| standby commit | 0.30 | 0.45 | 0.42 | 3.02 |
| ack back | 0.07 | 0.09 | 0.07 | 0.08 |
| release decision | 0.03 | 0.06 | 0.03 | 0.05 |
| release call (frame out) | 0.27 | 0.37 | 0.27 | 0.41 |

- **No frame waits two cycles** (0 of 1341 frames over the three
  workloads): the guest sends one frame per transaction, the reply with
  its ACK piggybacked, so the guessed bare-ACK-then-reply split never
  happens with this client. The 200-300 us coalescing wait would only
  add to every hold; not built.
- **The largest part outside the pause is the standby's commit**, and
  of it the record file (create, write, fsync, rename, directory
  fsync): 0.25 / 0.33 / 2.33 ms p50 of 0.30 / 0.42 / 3.0 (new
  `checked-t` stamp; the rest is the CRC check and the device-state
  rebuild). The release call is QEMU's: the frame is at the switch
  before the reply is read, so a release without waiting for the reply
  would not move it.

**The change:** a receiver promoted by its own detector keeps the
record in memory (`receiver::Held`; the receive buffer is reused across
batches) and its promotion redoes the pages only if the apply had not
finished. File commit stays for crash points, the archive and
rig-driven promotions (`commit memory|file` in `receiver.log`).

| cell | build | hold p50 ms (runs) | hold p99 ms (runs) | pause p50 ms | standby commit p50 | seal p50 | send p50 | sup CPU ms/cut | standby apply ms |
|---|---|---|---|---|---|---|---|---|---|
| txn | before | 2.91..6.37 | 7.41..15.10 | 1.789..3.849 | 0.39 | 0.32 | 0.32 | 0.966..2.145 | 0.214..0.457 |
| txn | after | 2.58..5.27 | 3.42..11.22 | 1.733..3.668 | 0.07 | 0.25 | 0.23 | 0.917..1.680 | 0.148..0.303 |
| kv | before | 3.61..7.07 | 7.83..10.22 | 2.130..4.126 | 0.60 | 0.44 | 0.48 | 1.189..2.483 | 0.354..0.643 |
| kv | after | 4.05..5.07 | 7.55..10.87 | 2.629..3.442 | 0.10 | 0.40 | 0.43 | 1.390..1.818 | 0.296..0.375 |
| writer | before | 14.12..22.27 | 19.08..43.76 | 5.428..9.014 | 3.46 | 2.33 | 3.37 | 5.479..7.329 | 2.420..4.232 |
| writer | after | 10.12..12.40 | 14.80..20.63 | 4.852..5.777 | 0.69 | 2.03 | 2.19 | 4.685..5.731 | 1.723..2.462 |

Promotion (same runs): `split-redo-ms` 0.6-1.2 (txn), 1.0-1.8 (kv),
6.2-9.7 (writer) before against 0.13-0.50 after (the device state's
file only; `activated <E> redo-skipped` in every run); kill ->
promoted 62.5-81.0 ms before, 61.6-84.2 after: inside the detection's
own spread (54-68 ms).

Reading notes.

- The stage moves cleanly (txn 0.39 -> 0.07 ms, kv 0.60 -> 0.10, writer
  3.46 -> 0.69). The per-run hold p50 ranges of txn and kv overlap: the
  host's load moved 8 -> 24 during the runs and the pause's spread (up
  to 2 ms) is larger than the 0.3-0.5 ms taken out. The writer's do not
  overlap (14.1-22.3 -> 10.1-12.4 ms). Kept on the stage evidence.
- Limits: a receiver process that dies now loses the committed record
  with it (there is no promotion from the store after its death on the
  detector path anyway); the rig's crash points still test the file
  commit, not this one.

## Hot path: the cut file without O_TRUNC, a reused cut buffer, coalesced apply (TASK-0163)

The fork's `x-bennu-cut` created its file with `O_TRUNC` inside the
pause: every cut freed the file's tmpfs pages and the copy allocated
them again. It now keeps the file open for the session and writes from
offset 0 (qemu a4a5f73eb67); the supervisor reads the length the reply's
sizes give into the buffer of the batch before and moves the device
state instead of cloning it; the standby writes each run of adjacent
pages in one `pwrite`.

`eval-fused-{txn,kv,writer}-clear`, seeds 1..3, interleaved per seed
and cell: before = master fc2ec1a with qemu dad9e740b3e9, after = this
change. Host load 77-130 (1 min), 48 CPUs: heavily loaded, so the hold
and pause ranges are wide; QEMU's own split is the steady signal.

| cell | build | hold p50 ms (runs) | hold p99 ms (runs) | pause p50 ms | QEMU scan+copy ms | sup CPU ms/cut | standby apply ms |
|---|---|---|---|---|---|---|---|
| txn | before | 3.89..6.98 | 5.92..33.79 | 2.508..4.471 | 0.315..0.433 | 1.614 | 0.274 |
| txn | after | 3.80..7.35 | 9.97..25.41 | 2.522..4.882 | 0.165..0.179 | 1.379..1.579 | 0.245..0.284 |
| kv | before | 4.66..9.44 | 13.12..41.94 | 3.136..5.529 | 0.604..0.720 | 1.779..2.110 | 0.353..0.486 |
| kv | after | 4.67..7.90 | 10.42..25.47 | 2.968..4.753 | 0.266..0.300 | 1.830..1.942 | 0.355..0.473 |
| writer | before | 17.64..20.38 | 58.83..69.86 | 8.528..9.935 | 4.977..5.346 | 7.176 | 2.903..3.319 |
| writer | after | 13.22..22.99 | 22.32..55.69 | 4.949..8.932 | 1.835..1.997 | 7.151 | 2.333..2.871 |

Reading notes.

- **The truncate was most of the copy:** scan+copy halves on txn and kv
  and falls to 37 % on the writer (4.5 MB per cut), ranges apart. The
  writer's pause follows (8.5-9.9 -> 4.9-8.9 ms); on txn and kv the
  0.15-0.4 ms is inside this load's pause spread. The file stays at its
  largest recent cut (it shrinks once more than four times the cut
  written), so a seed's full-RAM file is given back at the next cut.
- **Seal and supervisor CPU did not move measurably** with the reused
  buffer (seal p50 2.7 ms on the writer both ways): the CRC and the
  device delta dominate it, not the read. Kept: the read by length is
  needed now that the file has a stale tail.
- **Coalesced apply** helps the writer (adjacent pages) a little and kv
  (scattered keys) not at all.
- **Tried and dropped:** header and payload in one vectored write, and
  the replication socket's timeouts set only when the deadline moves
  (two `setsockopt` per write and read): no change seen in the send
  stage (txn 0.30-0.34 ms, writer 4-5 ms at this load).
- Oracle and plants: `just e2e` (the RAM and device oracles, the
  gate plants) on the merge.

## Fewer QMP monitors: the waterlevel poll opt-in (TASK-0160)

The supervisor sampled `x-bennu-queue` every 20 ms on a monitor of its
own on every queue-gated run. It is now `--waterlevel yes`, set by the
weather runs (whose report reads `queue.log`) and off elsewhere.

Interleaved B (poll on) vs C (poll off), both with this section's QEMU,
3 seeds, load 100-117: stop notifiers (QEMU's `paused-t` ->
`stopped-t`, per-run p50) txn 0.77-1.01 vs 0.62-1.24 ms, kv 0.63-0.81
vs 0.62-0.97, writer 0.58-1.01 vs 0.57-1.04; pause p50 txn 3.25-5.02
vs 2.95-4.44, kv 3.43-3.98 vs 2.74-6.29, writer 5.68-8.30 vs
6.59-8.59. No difference shows: one monitor fewer is not seen in the
STOP/RESUME event fan-out at this load. Kept (asked for, and 50 queries
a second fewer on the shipping path); **the gate and supervisor
monitors were not merged**: removing a whole monitor bought nothing
measurable, so merging two (sharing one connection between the event
reader and the command path) is not worth its code.

Both runs of `eval-fused-writer-clear` seed 3 (B and C) failed the
rig's 250 ms heartbeat -> promoted bound at load ~117: the device-state
load took 400-522 ms (the known E-297ee2da class); `activated 153
redo-skipped`, checker PASS.

## Where the promotion's device-state load goes under load (TASK-0173)

`receiver.log` now carries a `device-load-stat` line per promotion: over
`migrate-incoming` -> paused, the standby QEMU main thread's on-CPU time,
run-queue wait and blocked time, its other threads, faults, the polling
thread, and the kernel function (`wchan`) the main thread slept in,
sampled every 0.5 ms. `partition-qemu-dies`, 128 MiB, debug build, ms:

| runs | rigs at a time | host load | device load | over 100 ms | what the tail was |
|---|---|---|---|---|---|
| 20 | 4 | 56-61 | 5-19 | 0 | - |
| 20 | 4 | 83-112 (45 busy loops) | 7-251 | 1 | 251: 90 waiting, 155 blocked |
| 20 | 4 | 145-160 | 13-275 | 5 | 4 of 5 blocked 129-248 on `rtnl_lock` |
| 20 | 1 | 144-161 | 10-118 | 1 | 118: 101 waiting for a CPU |

- **The tail over ~120 ms is `rtnl_lock`, not starvation** (hyp
  H-cf03e4d5 falsified, H-e5ead024). virtio-net's load sets the tap's
  offloads and header length; every tap ioctl takes the kernel's global
  RTNL mutex, and the other rigs' namespace, veth and `tc` work holds
  it. One rig at a time it never showed.
- **Below it, the spread is run-queue wait** of QEMU's main thread (50-90%
  of each load at load 150); QEMU's own work is 4-6 ms at every load,
  blocked time 1-26 ms (`__synchronize_srcu`: KVM memslot updates).
- e2e already runs the promotion-timed journeys one at a time
  (TASK-0172). A dedicated host has no rig churn; whether a real host's
  network changes ever hold RTNL that long is a lab question.

## Live seed until it converges (TASK-0155)

`--live-seed N` is now a cap: passes go on until one finds at most 256
pages (`small`), finds no fewer than the pass before (`not-shrinking`),
or reaches N (`cap`); `supervisor.log` says which (`seed-end`). Before
= `ls2` (two passes, as before), after = `ls8`, same binary (with cap 2
the rule runs the same two passes). 8 GiB, 1 vCPU, SMP guest, debug
build, seeds 1..3 interleaved, one run at a time, host load 41-100. The
replication link shaped by netem (new eval modifier `100m`). First cut:
pages it carried, pause (stop .. resumed), ms; steady pause p50 of the
same run.

| cell | passes after (pages each) | end | first-cut pages ls2 -> ls8 | first-cut pause ls2 -> ls8 | steady pause p50 |
|---|---|---|---|---|---|
| kv, 1 Gbit | 40k, 1.4k, 170-210 | small | 151-194 -> 0-24 | 4.9-11.6 -> 4.2-10.1 | 4.0-7.4 |
| kv, 100 Mbit | 40k, 2.6k, 920, 440-570, ~300 ... | small (1), not-shrinking (2) | 913-1024 -> 287-321 | 10.4-18.9 -> 8.5-19.1 | 3.6-13.1 |
| writer, 100 Mbit | 40k, 1.2-1.5k, then ~1.1k flat | not-shrinking at pass 5 | 1099-1113 -> 1100-1102 | 6.2-9.3 -> 9.7-21.8 | 6.0-15.4 |

Reading notes.

- **The guessed unbounded first-cut pause did not show.** What a pass
  leaves dirty saturates at the guest's hot set (writer about 1100
  pages, kv 300-2600 depending on the pass's length), whatever the
  link's speed, and copying a thousand pages at the cut costs about a
  millisecond. The pause is the cut's fixed cost plus host noise, before
  and after.
- **The loop does its job where a set still shrinks:** kv's first cut
  carries 3x fewer pages at 100 Mbit and nearly none at 1 Gbit. On the
  writer it stops at pass 5 and says `not-shrinking`: a hot set larger
  than a pass's worth cannot be seeded away, only cut.
- After within 3x the steady p50, or named: every ls8 run but one; the
  writer at 100 Mbit seed 3 (21.8 against 6.3 ms) ended `not-shrinking`.
- **The 100 Mbit cells do not hold a steady state.** kv and writer
  replicate more than 100 Mbit carries, so acks slow down: writer runs
  never reached the kill ack (client too slow, exit 1), and kv seed 1
  hit the rig schedule's witness blip with a lease read in flight
  (TASK-0175). The seed and the first cut come before either.
- The oracle journeys (`poc-c-live-seed-oracle`, `-skip-pass`,
  `poc-c-reseed-*`) now run with cap 8: at 128 MiB on veth pass 2 is
  already `small` (126-133 pages), so they still take two passes; equal,
  and the plant still names the skipped pass.

## Replication through WireGuard (TASK-0141, AC 1)

Cells `eval-fused-kv` and `eval-pocj-kv` against the same cells with
`-wg`: the rig puts a WireGuard tunnel (`tunnel.rs`, kernel `wg0`, a key
pair made per run, MTU 8920 on the 9000-byte replication segment)
between the two data nodes, and the batch stream, its acks, the
heartbeats and the detector's probe use the tunnel addresses (the
receiver listens on 10.0.4.2, which exists only on `wg0`). The witness
and fence traffic stay clear. Commit cd35c11 plus the change, seeds
1..3 interleaved, one run at a time, host load 3.4-5.0, 48 CPUs.
`just eval-table 3 1 "fused-kv fused-kv-wg pocj-kv pocj-kv-wg"`, 0 of
12 runs failed. Seed = the first batch (5226 pages + device state, 21.4
MB), first byte received to whole batch received at the standby.
False detections = the standby's `suspected` lines before the fault;
heartbeat gap = the largest `max-recv-us` before it.

| cell | pause p50 ms | hold p50 ms | kill -> next reply ms | steady MB/s | seed MB/s | false detections | heartbeat gap max ms |
|---|---|---|---|---|---|---|---|
| fused kv | 1.6-3.6 | 4.7-9.6 | 213 | 26-32 | 205-495 | 0, 0, 0 | 10.1-10.7 |
| fused kv wg | 1.8-2.4 | 5.8-8.3 | 217 | 28-30 | 175-340 | 0, 0, 0 | 10.5-12.3 |
| pocj kv | 1.5-3.5 | 4.7-8.8 | 57-70 | 27-32 | 267-504 | 0, 0, 0 | 10.2-10.4 |
| pocj kv wg | 1.6-3.6 | 5.2-9.6 | 59-81 | 26-32 | 306-449 | 0, 0, 0 | 10.1-10.5 |

Reading notes.

- **No cost shows in hold or failover at this scale.** Hold p50 and
  kill -> next reply overlap the clear cells; the steady stream (about
  30 MB/s, 0.5 MB per cut) is far below what the tunnel carries. Three
  runs per cell on a loaded shared host: a difference under a
  millisecond of hold would not show.
- **The seed is where encryption could cost.** The fused wg seeds were
  175-340 MB/s against 205-495 clear, but pocj wg was 306-449 against
  267-504, so the ranges overlap and the sample says nothing firm. The
  128 MiB seed takes 45-120 ms either way. At 8 GiB over a real NIC the
  crypto runs on the sending and receiving cores: measure there (lab,
  TASK-0140) before trusting this row.
- **The tunnel did not disturb detection:** no `suspected` before the
  fault in any run, and heartbeat gaps stay at the 10 ms period plus
  scheduler noise (12.3 ms worst, wg).
- One kernel and one CPU pool: veth plus WireGuard measures the
  protocol's extra work, not a NIC's. Measured with the witness and
  fence traffic clear; since TASK-0141 AC 2 the rig's tunnel also
  carries the witness traffic (a three-node mesh) and every node drops
  packets for a tunnel address that did not come out of `wg0`; these
  cells were not re-run after that change.

## Seed pass 1 off the main loop (TASK-0152)

`x-bennu-seed-pass` held QEMU's main loop for the dirty sync and the walk
of the bitmap snapshot plus the index write (2M pages for pass 1 at 8
GiB). The fork now runs it as a coroutine QMP command: sync and snapshot
under the BQL, the walk and the write on the thread pool while the
coroutine yields. Longest echo wait across the seed (pinger, 10 ms
apart, `seed-hold`), seed pass 1's `sync-us` and `scan-us` from
`supervisor.log`, steady hold p99 from `policy-report` (the rejoins run
no client after `ready`). Seeds 1..3, one run at a time, host load
2.2-3.6, 48 CPUs; before = 611dc32's fork (b3ef6c4), after = 168a84b.

| case | before: longest wait ms | before: pass 1 sync + walk ms | after: longest wait ms | after: pass 1 sync ms (walk, off the loop) | steady hold p99 ms (before; after) |
|---|---|---|---|---|---|
| eval-fused-kv-m8192-ls2 | 126, 106, 55 | 36+89, 16+90, 16+44 | 26, 37, 26 | 35 (97), 36 (96), 35 (95) | 16.1, 11.9, 12.2; 16.5, 15.8, 15.2 |
| rejoin-full-m8192 | 125, 60, 96 | 32+92, 20+44, 26+77 | 29, 29, 19 | 33 (99), 33 (98), 26 (79) | - |

Reading notes.

- **The walk no longer holds output.** In every before run the longest
  wait was the whole command within 10 ms; after, it is about the sync.
- **AC (within 2x steady p99) is met in 5 of 6 runs, not all.** Fused
  seed 2 waited 37.1 ms against 2 x 15.8 = 31.6. What remains is the
  dirty sync of the 8 GiB slot (26-36 ms), measured later to be mostly
  `KVM_CLEAR_DIRTY_LOG`, not `KVM_GET_DIRTY_LOG`: see "Seed pass 1's
  dirty clear in chunks" (TASK-0180).
- The walk itself got slower (95-99 ms against 44-92) on a worker
  thread; it delays only the QMP reply, which the supervisor waits for
  anyway, and other commands of the QMP dispatcher.
- Since this task the seed pinger starts right after the queue install
  (was: at guest boot): an echo reply across the install hit the
  oracle's install window (FORMATS.md "Gate gaps", `unknown-frame` once
  in the first gate run with `seed-pass-hold`). The seed passes come
  later, so the window measured is the same.
- Bite: `seed-pass-hold` (e2e, timed lane) runs the fused cell and fails
  when the longest wait reaches sync plus half the walk; on the old fork
  it failed (128.9 ms; sync 35, walk 90), on the new one it passed (35.0
  ms; sync 35, walk 95).

## Seed pass 1's dirty clear in chunks (TASK-0180)

After TASK-0152 the rest of seed pass 1's main-loop hold at 8 GiB was its
"dirty sync". Split with a temporary timing print in the fork (3 runs,
load 3.6-4.3): `memory_global_dirty_log_sync` (`KVM_GET_DIRTY_LOG` and
the merge into QEMU's bitmap) 3.2-3.7 ms, the snapshot and clear 32.0-32.5
ms. With manual dirty-log protect and `KVM_DIRTY_LOG_INITIALLY_SET`, the
first `KVM_CLEAR_DIRTY_LOG` write-protects every page of the slot: that
is the cost, about 4 ms per GiB (hyp H-1a156d6a). The fork now snapshots
and clears 256 MiB at a time and lets the main loop run between chunks
(a write between the sync and its chunk's clear is either in this pass
or left set in KVM for the next sync, as before). Longest echo wait
(`seed-hold`, pinger 10 ms apart), seed pass 1's `sync-us` (now the
wall time of the sync and all chunks), steady hold p99 from
`policy-report` (fused cell only; the rejoins run no client after
`ready`). Before = fork 3d8dbed, after = 6049deb; seeds 1..3, one run at
a time, 48 CPUs.

| case | load | before: longest wait ms | before: pass 1 sync ms | after: longest wait ms | after: pass 1 sync ms | steady hold p99 ms (before; after) |
|---|---|---|---|---|---|---|
| eval-fused-kv-m8192-ls2 | 3-4 | 26.8, 32.7, 32.7 | 35, 36, 36 | 3.1, 3.3, 1.7 | 17, 16, 16 | 14.9, 13.0, 15.8; 11.1, 13.7, 11.6 |
| eval-fused-kv-m8192-ls2 (seed 4) | 65-83 | 16.8 (seed 1) | 26 | 8.6 | 24 | -; 22.1 |
| rejoin-full-m8192 | 60-77 | (TASK-0152 after, load 2-4: 29, 29, 19) | - | 7.1, 8.0, 13.5 | 26, 25, 27 | - |

Reading notes.

- **The clear was the hold, not the ioctl that reads the log.** The
  read is 3-4 ms and stays under the BQL in one piece.
- **AC (within 2x steady p99, every run) is met** in the six after-runs
  above: the fused cell's worst is 3.3 ms against 2 x 11.1; the
  rejoins' worst 13.5 ms at load ~65 against the fused cell's 2 x 11.1
  at low load (the rejoin has no steady hold of its own). Before, two of
  three fused runs missed (32.7 against 2 x 13.0 and 2 x 15.8).
- The total of sync and clear fell from 35 to 16 ms at low load: the
  chunked clears are cheaper in sum, not only shorter each; not
  investigated.
- Under load the longest wait is host jitter (8.6-13.5 ms at load
  60-83), no longer the sync.
- Bite: `seed-pass-hold` now judges the echoes in flight during seed
  pass 1's command only (the run-wide longest wait includes the first
  cut's stopped pause: 20.6 ms in a gate run at load ~80) and fails when
  their longest wait reaches half of pass 1's `sync-us` (held whole:
  0.65-0.93; in chunks: 0.11-0.22, load 3-88). Old fork: red (24.3 ms
  against a 26 ms sync, load ~45); new fork: green (4.5 against 20).

## Guest throughput: CPU and memory benchmark, and the cut's page copy in parallel (TASK-0184)

The guest runs `bennu_bench` (crates/bennu-guest `bench.rs`), a thread
that never sleeps: `cpu` (an xorshift loop in registers, millions of
iterations/s) or `mem<MiB>` (overwrites every byte of a buffer of that
size, pass after pass; MB written/s). The rate is taken on the host
clock from `work.log` (the rig stamps each work line as it reaches the
console): kvmclock stands still while the cut has the VM stopped, so a
rate on the guest's clock hides the pauses (hyp H-a86b2974: 17.5 % of
host time missing on the guest's clock, 16.9 % paused; the eval table's
older "guest work/s" column has this bias).

Cells (`just bench-table`): unprotected = `bench-<w>` (the fork's QEMU,
RAM in a shared tmpfs file, no supervisor, no tracking); protected =
`measure-<bg|periodic>-<w>`, no client, so `bg` (the default output-bg)
cuts only in the background (1 s after the last cut, one batch in
flight) and `periodic` ticks every 50 ms (ticks are skipped while a
batch is in flight, so with big batches it runs back to back). 30 s
window after 5 s warmup; one vCPU; raw pages over the clear veth link.
3 runs per cell, interleaved. Before = fork 6049deb1 (one writev),
after = fork 7b8d59d5 (four threads, below); load 16-21 (before) and
11-22 (after), 48 CPUs (Xeon E5-2697 v2, no PML). Slowdown = 1 - protected
/ unprotected, over the extremes of both ranges. cpu was run before only:
its cuts (24-44 pages) stay on the one-writev path.

| workload (guest RAM) | policy | fork | unprotected work/s | protected work/s | slowdown | cut pause p50 ms | paused % | pages/batch | cuts/s | repl. MB/s |
|---|---|---|---|---|---|---|---|---|---|---|
| cpu (128 MiB) | bg | before | 377-398 | 376-398 | none measurable | 2.1-3.9 | 0.2-0.4 | 44 | 1.0 | 0.18 |
| cpu (128 MiB) | periodic | before | 377-398 | about 340 | 10-15 % | 2.1-6.1 | 4.5-19 | 24 | 20 | 2.0 |
| mem64 (128 MiB) | bg | before | 5303-5567 | about 4842 | 9-13 % | 28-31 | 2.9-3.2 | 16.4k | 1.0 | 67 |
| mem64 (128 MiB) | bg | after | 5138-5583 | 4877-5395 | 0-13 % | 9-17 | 0.9-2.0 | 16.4k | 1.0 | 67 |
| mem64 (128 MiB) | periodic | before | 5303-5567 | about 3596 | 32-35 % | 25-32 | 15-16 | 16.4k | 4.9-5.5 | 330-368 |
| mem64 (128 MiB) | periodic | after | 5138-5583 | 2711-3876 | 25-51 % | 10-14 | 6.9-9.3 | 16.4k | 5.7-6.3 | 382-427 |
| mem512 (1 GiB) | bg | before | 5225-5375 | 3185-3379 | 35-41 % | 186-246 | 16-18 | 131k | 0.73-0.83 | 395-449 |
| mem512 (1 GiB) | bg | after | 5265-5407 | about 3590 | 32-34 % | 68-91 | 6.7-8.1 | 131k | 0.73-0.83 | 395-449 |
| mem512 (1 GiB) | periodic | before | 5225-5375 | 3007-3364 | 36-44 % | 184-223 | 13-16 | 131k | 0.60-0.83 | 323-449 |
| mem512 (1 GiB) | periodic | after | 5265-5407 | 3256-3693 | 30-40 % | 68-87 | 6.8-7.7 | 131k | 0.80-0.87 | 431-467 |
| mem2048 (3 GiB) | bg | before | 3801-4923 | 3059-3378 | 11-38 % | 712-822 | 11-13 | 525k | 0.13-0.17 | 287-359 |
| mem2048 (3 GiB) | bg | after | 4287-4972 | 3475-3743 | 13-30 % | 219-323 | about 3.7 | 525k | 0.13-0.17 | 287-359 |
| mem2048 (3 GiB) | periodic | before | 3801-4923 | 3051-3233 | 15-38 % | 712-904 | 8.6-14 | 525k | 0.10-0.17 | 216-359 |
| mem2048 (3 GiB) | periodic | after | 4287-4972 | 3083-3918 | 9-38 % | 217-460 | 3.0-5.5 | 525k | 0.07-0.20 | 144-431 |

QEMU's page copy (`copy-us` p50, non-seed cuts, per run): mem64 22-29
-> 6.5-10.6 ms, mem512 180-226 -> 65-85 ms, mem2048 697-884 -> 203-429
ms. A full cycle (cut to release, what a reply would wait) is
untouched by the change: mem512 1.0-1.6 s, mem2048 4.0-7.2 s, mostly the
supervisor's seal (0.26-0.36 s at 512 MiB, 1.0-1.8 s at 2 GiB) and
ship+ack (0.65-0.95 s, 2.6-5.6 s).

Reading notes.

- **A CPU-bound guest pays only the pauses.** About 2-4 ms per cut
  under this load (device save about 0.8 ms of it); at one background
  cut a second that is not measurable, at 20 cuts/s (periodic) 10-15 %.
- **A memory-bound guest pays twice.** The pause was nearly all page
  copy: one writev of every dirty page into the tmpfs cut file, about
  2.3 GB/s, 95 % of the pause at 512 MiB and 2 GiB. And with the
  pauses at 7-8 % after the fix, mem512 still writes 32-34 % slower
  than unprotected: the rest is presumably KVM's dirty logging (a
  write-protect fault per page re-dirtied after each clear; this host
  has no PML). Inferred, not measured: hyp H-ff1e68a8. It is not in
  Bennu's code; a host with PML, or fewer cuts, is the lever.
- **The fix: four threads through a mapping.** tmpfs takes the inode
  lock on every write(2): pwrite of 512 MiB from 1, 2, 4 or 8 threads
  took about 170 ms each in a microbenchmark on this host, while memcpy
  into a shared mapping of the same file took 174, 89, 47 and 40 ms.
  The fork now copies a cut of 16 MiB or more of index and pages by four
  threads through a mapping kept between cuts (growth fallocated first,
  so a full tmpfs fails the cut instead of raising SIGBUS); smaller cuts
  keep the writev. copy-us fell 2.1-3.5x at 512 MiB (hyp H-b1f52372),
  the pause 186-246 -> 68-91 ms, the paused share about 2.3x; mem512's
  rate under output-bg rose from 3185-3379 to about 3590 MB/s.
  periodic mem64 got more cuts per second (4.9-5.5 -> 5.7-6.3) with
  the shorter pause, hence more re-dirty faults: its rate did not
  improve and its range is wide.
- **Output under a memory-heavy guest is slow.** Each batch of 512 MiB
  takes about a second to seal, ship and acknowledge, 2 GiB 4-7 s, and
  output is held that long. With such a guest from boot, the
  transaction client's first connect failed on ARP (three tries a
  second apart) in a silence run: replies wait for whole-working-set
  batches. Not a throughput number, but the bigger cost for a service.
- The seed cut (about 20 MiB at 128 MiB RAM) also takes the parallel
  path: every e2e oracle journey checks the mapped copy byte for byte,
  and `poc-c-oracle` checks the split (`check_copy_threads`; red against
  a fork built without the parallel path).
- Limits: one host, all three nodes on it; one vCPU; the shared host
  was loaded (11-22) and the 2 GiB unprotected baseline varied 3.8-5.0
  GB/s; replication bandwidth here is a veth, not a NIC (2 GiB batches
  would need about 4 s each at 1 Gbit).
