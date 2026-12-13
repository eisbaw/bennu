# Guest workload profiles (TASK-0087)

Commit fe3f8db77599, qemu 95c8c7b4366f; host load (1/5/15 min) 7.61 8.06 26.13 before, 48 CPUs. `just guest-profile`: guest RAM file sampled every 100 ms for 10 s after a 3 s warm-up; no client, no supervisor. A page rewritten with equal bytes counts as unchanged.

```
bennu-profile 1
workload idle
interval-ms 100
intervals 100
pages-changed-per-interval p50 15 p90 16 max 25
dirty-rate pages/s 155 MB/s 0.64
hot-set pages 33 MiB 0.13
bytes-changed-per-page mean 16 p50 8 p90 35
changed-bytes-share 0.004
pages-with-bytes-changed 1..8 0.561
pages-with-bytes-changed 9..64 0.419
pages-with-bytes-changed 65..512 0.019
pages-with-bytes-changed 513..2048 0.000
pages-with-bytes-changed 2049..4096 0.000
bennu-profile 1
workload writer
interval-ms 100
intervals 100
pages-changed-per-interval p50 1028 p90 1044 max 1058
dirty-rate pages/s 10248 MB/s 41.98
hot-set pages 1069 MiB 4.18
bytes-changed-per-page mean 1 p50 1 p90 1
changed-bytes-share 0.000
pages-with-bytes-changed 1..8 0.989
pages-with-bytes-changed 9..64 0.010
pages-with-bytes-changed 65..512 0.001
pages-with-bytes-changed 513..2048 0.000
pages-with-bytes-changed 2049..4096 0.000
bennu-profile 1
workload kv
interval-ms 100
intervals 100
pages-changed-per-interval p50 219 p90 233 max 396
dirty-rate pages/s 2205 MB/s 9.03
hot-set pages 2326 MiB 9.09
bytes-changed-per-page mean 136 p50 57 p90 233
changed-bytes-share 0.033
pages-with-bytes-changed 1..8 0.388
pages-with-bytes-changed 9..64 0.128
pages-with-bytes-changed 65..512 0.467
pages-with-bytes-changed 513..2048 0.007
pages-with-bytes-changed 2049..4096 0.011
```
