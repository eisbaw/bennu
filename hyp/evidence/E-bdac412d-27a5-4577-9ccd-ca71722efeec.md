---
id: E-bdac412d-27a5-4577-9ccd-ca71722efeec
title: 'Rule applied: (i) AC1 journeys 3/3 PASS for each of periodic, sense, idle, output (seeds 11-13, failover 212-325 ms); (ii) idle-workload MB/s vs periodic 4.08-4.10: output 0 ok, idle 3.99-4.02 ok, sense 7.9-10.2 FAILS; (iii) writer MB/s <= 2 x 46.2: all pass (max 78.7, idle); txn hold p50 among qualifying: output 10.65-15.64 < periodic 38.35-39.34 < idle 40.91-41.12 ms. Winner: output'
tags: []
data:
- D-8d80e70d-e424-42ff-b9ce-75afbdbc0d17
- D-c4c02596-76ba-4088-9e83-d5c54d277cb2
- D-37cca767-b8ad-4b7d-880f-74e04cbd9901
archived: false
created_at: 2026-12-13T12:10:34.705026014+00:00
updated_at: 2026-12-13T12:10:34.705032304+00:00
kind: evidence
source: just poc-policies 3 1 on f34eb16 (target/poc-policies/20261213T125658-1254176), remus-rig policy-report; just poc-soak 3 poc-d-<policy> 11
locator: report; target/poc-soak/20261213T13*-poc-d-*
observed_at: 2026-12-13T12:10:34.693041183+00:00
---
