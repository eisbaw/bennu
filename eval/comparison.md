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
