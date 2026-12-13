---
id: TASK-0087
title: Realistic writer workload for the guest (instrument)
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T21:53:24Z'
updated_date: '2026-12-13T23:05:48Z'
labels:
  - infra
  - wave-4
dependencies: []
ordinal: 87000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
COMPASS: TASK-0077 (delta encoding) and TASK-0075 (pre-ship) are flattered by the RAM writer, which rewrites whole pages while changing almost no bytes. Add a guest workload closer to a real service, e.g. a small key-value store or a log-structured writer with skewed key popularity. Record its dirty rate, hot-set size and bytes changed per dirty page. Keep it simple; one workload is enough.
<!-- SECTION:DESCRIPTION:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
Landed (0f8f775 guest, fe3f8db profile, c1106a2 eval/guest-profile.md). bennu_kv=OPS:MS in the guest (crates/bennu-guest/src/kv.rs): 32768 keys, Zipf s=0.99, keys spread over slots by a fixed permutation, value 32..256 random bytes per put in a 256 B slot, 16 B index entry, 32 B record into a 2 MiB circular log; poc::KV = 20 puts per 10 ms. Characteristics (just guest-profile, 100 ms sampling, content diff of the RAM file): kv 2205 changed pages/s (9.0 MB/s), ~229 pages per 100 ms, hot set 2326 pages (9.1 MiB) over 10 s, bytes changed per changed page mean 136 p50 57 p90 233, 3.3% of changed-page bytes differ; RAM writer 10248 pages/s, hot set 1069 pages, 1 byte per page; idle guest 155 pages/s, hot set 33 pages, 16 bytes per page. Read for TASK-0077: kv's dirty pages carry ~30x fewer changed bytes than a page, but ~0.5 of them have 65..512 changed bytes, so a sub-page XOR/zero-run encoding gains less than on the RAM writer (1 byte). The hot set is nearly the whole store: Zipf spread over 16 keys per page touches every value page in 10 s. Limits: a page rewritten with equal bytes counts as unchanged (KVM would ship it); the scan is not atomic. Both writers print 'bennu-guest: work <name> <count> <ms>' each second for the guest work rate.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Guest key-value workload (bennu_kv, Zipf) with its RAM profile recorded in eval/guest-profile.md: 2205 pages/s, hot set 9.1 MiB over 10 s, 136 bytes changed per changed page (mean).
<!-- SECTION:FINAL_SUMMARY:END -->
