---
id: E-a02f164e-7fcc-4cbc-b147-ffbfa4cb1c8e
title: A one-constant edit recompiles bennu-rig (opt-level 3, test and dev share artifacts) in 8 s at load ~39 but 228 s under 66 busy loops (load ~66); codegen-units 16 was slower still (over 530 s, stopped); gate run 8 test build took 10 min 31 s at load ~90
tags: []
archived: false
created_at: 2026-12-16T00:46:57.888025537+00:00
updated_at: 2026-12-16T00:46:57.888042803+00:00
kind: evidence
source: 'scratchpad ctime.sh (TASK-0172): touch-free one-constant edit of reprotect.rs, cargo test --no-run then cargo build'
locator: ''
observed_at: 2026-12-16T00:46:57.837733447+00:00
---
