# Candidate comparison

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
