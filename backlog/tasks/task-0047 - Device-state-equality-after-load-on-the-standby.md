---
id: TASK-0047
title: Device-state equality after load on the standby
status: Done
assignee:
  - '@claude'
created_date: '2026-12-13T12:34:58Z'
updated_date: '2026-12-13T14:39:47Z'
labels:
  - poc
  - wave-2
dependencies: []
ordinal: 47000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
PRD gap 3 and the TESTING.md full-state oracle. Device state is checked only in transport today. migrate-incoming works once per process, so compare at promotion (before cont, save the standby's device state and compare it with the primary's at that cut), and at more cuts by loading the kept copy into a scratch, stopped QEMU. Absorbs TASK-0007 AC3; TASK-0007 AC5 (blind spots) is absorbed too.
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 At promotion in each journey run, the re-saved standby device state equals the primary's at that cut, modulo an ignore-list in acceptance/; each entry names one field and has a fixture showing it differs without the entry; no section wildcards. The compare prints how many sections and fields it compared, which must be >0 and include cpu and kvmclock
- [x] #2 Plant (in e2e): one named field is changed before delta::seal (CRC valid); the report names exactly <section>/<field>, not a CRC error
- [x] #3 Blind spots (state no capture path sees) are listed in acceptance/ (closes TASK-0007 AC5)
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
Supervisor --keep-dev DIR: each epoch's device state as cut, before any plant, kept on the primary's tmpfs. At promotion, after the load and before cont, the standby re-saves its device state (stock migrate to a file, x-ignore-shared, unlimited bandwidth; its own split step). After the journey: oracle::dev_compare(primary's state at the promoted epoch, re-save) modulo acceptance/devstate.ignore (exact field paths, reason each), skipping only the stock save's RAM section (RAM and ROMs have their own oracles); prints sections/fields compared, requires cpu and kvmclock. Fixture: a real pair trimmed to the ignored fields' sections; unit test shows each entry differs without it. Plant poc-c-dev-field: --plant dev-field sets serial/state/scr in the blob before delta::seal; the report must name exactly that field. Blind spots in acceptance/BLINDSPOTS.md. Branch task-0047-devstate, acceptance commit first.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0045/0046: (1) The PoC-C oracle now loads the kept device state into the resident standby (poc.rs load_device_state, after x-remus-load-blocks) before comparing ROMs, without cont: that is the natural place to save the standby's device state and diff it against reference.dev (but migrate-incoming is one-shot, so that standby can load nothing else afterwards). (2) pmemsave is refused while the standby waits in INMIGRATE ('Guest memory access not allowed during migration'); read it via /proc/<pid>/mem (rom_oracle read_block, Rig::qemu_pid) or after the load. (3) A standby loaded with announce-rounds 0 had a NULL virtio-net announce timer and crashed on reset; fixed in the fork (33bea261ab), so a promoted QEMU can now be reset/rebooted in tests. (4) human-monitor-command replies are JSON-escaped: qmp::hmp_text.

Landed d9bde8b (merge of 5063479 acceptance-only, b408285 code + qemu 138392c49c).
How: supervisor --keep-dev DIR keeps each epoch's device state as cut (before any plant). At promotion (load_and_cont, every PoC journey incl. PoC-A) the standby is saved by stock migrate to a file after its load and before cont (split-dev-resave-ms: ~6 ms resident, ~34 ms PoC-A, whose save carries all RAM). After the journey oracle::dev_compare(primary's state at the promoted epoch, re-save) modulo acceptance/devstate.ignore; report 'devstate' in each run: 'dev-compared sections 32 fields 20279 (... includes cpu, kvmclock)'; it errors if cpu or kvmclock is missing on either side.
Structural, not an ignore entry: the stock save's 'ram' section is skipped (x-remus-cut device state has none; RAM and ROMs have their own oracles).
Ignore-list (3 single fields, fixtures acceptance/devstate/{globalstate,rtc}): globalstate (41)/runstate and /size (x-remus-cut records running on purpose via global_state_store_running; the standby saves paused); mc146818rtc (14)/cmos_data (rtc_pre_save recomputes the clock bytes; seen as byte 0 seconds 05->06 in PoC-A). tests/devstate_ignore.rs: each entry alone differs without it; mutants (drop the rtc entry; ignore everything) fail the tests.
Red then green, kvmclock: first runs showed kvmclock (7)/clock differing in every journey (e.g. 0x567a565a vs 0x2aa697f8). Root cause in QEMU: kvmclock_pre_save re-reads KVM_GET_CLOCK unless runstate_paused, which is set only when a running VM stops; a loaded, never-run standby therefore saved its own VM's clock AND cont then set that value: the re-save itself moved the promoted guest's clock back ~0.7 s. Fixed in the fork (qemu 138392c49c: post_load marks the clock loaded; pre_save keeps it until the VM runs). After: kvmclock equal, no ignore entry.
Plant poc-c-dev-field: --plant dev-field XORs serial/state/scr (UART scratch register, offset 9 in the 'serial' SECTION_FULL, located by oracle::section_fields_at) in every batch before delta::seal. Red: compare reports 'dev-differs serial (22)/state/scr 0x00 0x5a' (transport check and CRC pass). Green: the scenario requires exactly that one field and passes; journey PASS, gate PASS.
Gate: just e2e on the merge exit 0, 38 checks, 199 cargo tests. A previous e2e run failed once in the untouched 'capture' rig check (hyp H-421da0a2, 6 standalone reruns passed).
Limitations: compared at promotion only (TASK-0059 for more cuts); cmos_data ignored whole (TASK-0058); PoC-A2 ROMs not compared (BLINDSPOTS.md); the kvmclock fork patch needs the owner's review like the other fork commits; dev-field plant runs only under PoC-C.
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
Device state is compared after the standby loads it, in every PoC journey, modulo a 3-entry single-field ignore-list with real fixtures; a planted field changed before seal is named exactly; a kvmclock bug that made the re-save move the promoted guest's clock was fixed in the fork. Blind spots in acceptance/BLINDSPOTS.md. Merge d9bde8b, just e2e green.
<!-- SECTION:FINAL_SUMMARY:END -->
