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
