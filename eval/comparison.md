# Candidate comparison

Commit fe3f8db77599, qemu 95c8c7b4366f;
host load (1/5/15 min) 5.27 9.52 32.50 before, 8.45 8.23 26.38 after, 48 CPUs;
seeds 1..3, 0 runs failed. Ranges are min..max over the runs (one value: within 5%).

| candidate | workload | runs | pause p50 ms | hold p50 ms | kill -> next reply ms | MB/s | txn/s | guest work/s |
|---|---|---|---|---|---|---|---|---|
| fused | kv | 3 | 4.657 | 9.766..11.142 | 218.861 | 24.200..25.719 | 45.489..48.393 | 1597.222 |
| fused | txn | 3 | 4.185..4.630 | 9.271..10.150 | 219.737 | 13.292 | 47.260..50.649 | - |
| fused | writer | 3 | 7.703 | 22.208..25.422 | 230.606 | 118.228..134.915 | 26.383..30.145 | 80761.905 |
| periodic | kv | 3 | 5.215 | 39.311 | 244.512 | 15.893 | 20.134 | 1644.562 |
| periodic | txn | 3 | 5.006..5.323 | 39.314 | 247.195 | 5.663 | 20.136 | - |
| periodic | writer | 3 | 7.565..8.355 | 39.352 | 247.757 | 90.202 | 19.666 | 82055.629 |
| unfused | kv | 3 | 5.283 | 10.129..11.829 | 219.366 | 22.665..24.027 | 42.430..47.837 | 1564.356 |
| unfused | txn | 3 | 5.010..5.651 | 9.538..11.966 | 219.769 | 11.931..13.441 | 42.897..48.913 | - |
| unfused | writer | 3 | 8.330 | 22.474..25.866 | 234.643 | 120.655..132.127 | 26.944..29.502 | 82382.979 |

Reading notes. Run with `just eval-table 3`. Every run is the production
path of `poc-c-production` without its plant (detector promotion, judged
PASS by the checker), killed on ack 150; pause, hold, MB/s and txn/s are
over the client's acks up to the kill. Candidates: fused (the TASK-0080
baseline: fused x-bennu-cut, no vmdesc, device-state delta, CRC-32C,
output-bg), unfused (the same with stop, cut, cont as three QMP
commands), periodic (fused, a cut every 50 ms). Workloads: txn (client
only), writer (1024 pages, one byte each, every 10 ms), kv (2000 puts/s
under a Zipf key law, `bennu_kv`). guest work/s is the writer's own count
(puts or page writes) from the guest console; the configured offer is
2000 puts/s and about 102400 page writes/s. kill -> next reply is
dominated by the client's TCP retransmit (about 200 ms), the same for all
candidates. Host shared with other jobs; load as above.
