---
id: TASK-0008
title: 'Journey: unprotected failover through the full rig'
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:04Z'
updated_date: '2026-12-13T05:32:03Z'
labels:
  - journey
  - wave-1
dependencies:
  - TASK-0004
  - TASK-0005
  - TASK-0006
ordinal: 8000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Negative control through the whole rig before any checkpoint code exists. Boot the guest in the primary namespace, run the client, kill the primary after K acks with no standby. Wired into just e2e as a fixture asserting FAIL with reason 'no promoted node'. Also establishes failure artifacts (TESTING.md 'Failure artifacts') and the replay recipe. Friction found is filed: tasks if confirmed, hyp if tentative.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 just e2e runs the scenario and asserts verdict FAIL with reason 'no promoted node' after at least K acks (not INVALID, not a crash)
- [x] #2 Each run writes one artifact directory with every field TESTING.md lists
- [x] #3 Replaying from the artifact directory alone reproduces the same verdict and reason
- [x] #4 Friction found during the walk is filed (tasks or hyp entries)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. Scenario 'unprotected': boot guest VM on primary (no standby), seeded schedule (witness flaps, repl netem), client, kill on K-th ack (Rig::kill_node: cuts, SIGKILL, reap), captures, rig.log, check. 2. Planted twin 'unprotected-noop-kill': rig logs link-down/kill/dead without acting; expect INVALID primary-emitted-after-kill. Expectations in acceptance/journey.expected (acceptance-only commit). 3. Artifact dir per run: schedule (seed), params (rig parameters, host kernel), qemu, guest (hashes, kernel-release), client.log, rig.log, capture/, verdict; pure completeness check asserted by the scenario. 4. remus-harness replay --run DIR re-judges from the dir alone and compares with DIR/verdict; selftest runs it on both journey dirs; cargo test with a fixture dir; just replay recipe. 5. Drop the rehearsal scenario. 6. Small seam in boot_vm (tap / spawn / wait-ready split) for TASK-0018. 7. Enforce e2e rig budget with timeout. 8. Mutations red->green, gate, commits, forward notes.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0001: e2e currently is 'e2e: lint test' with no body; the rig journey goes in its body. The 10-minute budget comment in the Justfile is not enforced yet.

forward-carried from TASK-0006: unprotected run gives FAIL with reasons 'reply-timeout' (client ends timeout; its --reply-timeout-ms bounds the run) and 'no-promoted-node'; see acceptance/fixtures/unprotected-no-promoted-node for the exact evidence shape (no standby lines in manifest, no promoted event, no query file). Replay = 'remus-harness check' on the artifact dir's files; exit 0/1/2 = PASS/FAIL/INVALID. failover-latency-ns includes up to one client interval of idle time.

forward-carried from TASK-0005: the 'rehearsal' scenario in crates/remus-rig/src/scenarios.rs is this journey with a plain endpoint instead of QEMU (schedule, manifest, client, ack-triggered faults and kill, captures, Rig::log_capture_evidence, remus-harness check -> FAIL reply-timeout + no-promoted-node); swap Rig::place_guest's veth+serve for QEMU's tap and reuse the rest. With real QEMU remove the detach_guest call in Rig::kill_node (it exists only because the stand-in's kernel TCP stack outlives its process). Artifacts already land in one --out dir (commands.log, capture/*.pcap, capture/summary, schedule, manifest, rig.log, client.log, verdict); QEMU identity, guest image hash and kernel version are still missing. Rig::append refuses decreasing stamps, so first-reply-after-kill (frame time) can abort a run: TASK-0028.

forward-carried from TASK-0006 (formats v2): rig.log v2 and query v2 (acceptance/FORMATS.md). The checker now needs: 'kill <primary> after-ack <seq>' with that ack in the client log at or before the kill; 'dead <primary>'; links cut before the kill; the query run after the client's end (its start stamp must be later than the end and the kill); 'emitted-after-kill' for EVERY manifest node, written after the query's done; a non-promoted standby emitting is FAIL unpromoted-node-emitted. Rig log lines are stamped when written; a captured frame's time goes in the first-reply-after-kill field. An ack at exactly the kill instant counts as before the kill.

forward-carried from TASK-0004: boot the guest with Rig::boot_vm(node, ip, mac, None) (QEMU_BIN and REMUS_GUEST come from the Justfile; e2e accepts only the defaults). Rig::kill_node works for VMs: it cuts the links, skips the stand-in detach (the persistent tap stays, so anything QEMU sent before dying still counts in emitted-after-kill), then SIGKILLs and reaps QEMU. Rig::announce refuses VMs (QEMU announce-self needs QMP, not wired yet). A node cannot boot a second VM yet: vm-<node>/ and the persistent tap 'guest' already exist (see TASK-0018 note). The run dir already holds the failure-artifact pieces: vm-<node>/qemu.cmdline (replayable, resolved binary), console.log, qemu.stderr, and the qemu and guest identity files (hashes checked against the booted files). The guest scenario's transactions() is the client + query + ids pattern to reuse.

Landed: merge f074720 (c61ee56 acceptance/journey.expected + README, 4a29083 code), then b6415fb (review fixes).
- AC1: selftest steps 'unprotected journey' (scenario unprotected: real guest under KVM on the primary, no standby, kill on the K-th ack via Rig::kill_node = cuts, SIGKILL, reap) and 'unprotected journey, planted no-op kill' (rig logs link-down/kill/dead without acting). Expected verdicts in acceptance/journey.expected: FAIL [reply-timeout, no-promoted-node] and INVALID [primary-emitted-after-kill]. Checked with harness types (Code::parse, Verdict::parse, Kind::exit_code), in order, exit code included. Gate: just e2e exit 0, 66 s, 118 cargo tests, 13 rig checks; journey 3.6 s, planted 3.5 s (1.4-2.8 s before the margin widening).
- AC2: every run dir holds seed+schedule (schedule), params (rig parameters, host kernel, remus-commit), qemu (path, version, sha256), guest (image hashes, kernel-release), manifest, client.log, rig.log, capture/*.pcap + summary, verdict, plus vm-primary/ and commands.log. artifacts::gaps maps each TESTING field to file+line; the scenario fails naming any gap.
- AC3: remus-harness check --run DIR / replay --run DIR share one judge (judge_run); just replay DIR. Tested by tests/replay.rs (no KVM: reproduce, weakened recorded verdict, tampered evidence -> INVALID no-kill, missing verdict, missing dir) and the selftest step re-judging both journey dirs. Limit: replay re-judges the evidence files, not the pcaps (TASK-0036).
- AC4: friction filed: TASK-0036 (replay vs capture), TASK-0037 (kill latency/semantics), TASK-0038 (one checker entry point); hyp H-bc6a543f (no-op SIGKILL with real cuts: falsified, caught only by a TCP retransmit race; gap G-17297099); TASK-0035 note on latency in INVALID runs.
Mutations red then green: honest kill made a no-op -> 'want FAIL [reply-timeout, no-promoted-node] got INVALID [primary-emitted-after-kill]'; planted run killed for real -> 'want INVALID ... got FAIL ...'; journey_mismatch ignoring reasons/exit -> unit test fails.
Rehearsal dropped: the journey covers all of it (schedule, witness flaps, repl netem, ack trigger, captures, checker). detach_guest stays for stand-ins: capture scenario still kills a stand-in with kill_node.
Gotchas: (1) pcaps are binary; the completeness check reads them by existence. (2) QA under heavy load (144 busy loops/48 cores): K-th-ack-to-kill up to 0.57 s, so seeds with 5 post-kill transactions went INVALID client-idle-after-kill; schedule now has 100..130 post-kill transactions (pinned seed 1: 36 -> 135); same seeds under the same load 12/12. (3) Review was run after the first merge rather than before (owner rule); findings fixed in b6415fb. (4) The e2e timeout covers the rig run only, not lint/test.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Negative-control journey through the full rig with the real KVM guest and no standby, asserted FAIL reply-timeout + no-promoted-node from acceptance/journey.expected in just e2e, with a permanent planted no-op-kill run (INVALID). Each run dir holds every TESTING.md failure-artifact field (checked); remus-harness replay / just replay re-judges a run from its dir alone (tested). Rehearsal dropped. Follow-ups: TASK-0036, 0037, 0038; hyp H-bc6a543f.
<!-- SECTION:FINAL_SUMMARY:END -->
