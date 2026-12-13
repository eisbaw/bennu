---
id: TASK-0004
title: Minimal RAM-only x86-64 q35 guest with transaction server
status: Done
assignee:
  - '@claude'
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-13T04:50:54Z'
labels:
  - infra
  - wave-1
dependencies:
  - TASK-0003
  - TASK-0006
ordinal: 4000
---

## Description

<!-- SECTION:DESCRIPTION:BEGIN -->
Reference workload guest. RAM-only: immutable initramfs root, no block devices; all guest state is RAM + device state. Small kernel via linuxManualConfig from a committed config (tinyconfig + virtio-pci/net, serial console, no modules, no block layer needed), static busybox and a static Rust transaction server (TASK-0006 protocol) as init. Server keeps acknowledged records in RAM and answers the checker's ID query. QEMU command line: pinned pc-q35-X.Y, pinned -cpu, -nodefaults -no-user-config, explicit devices (virtio-net, serial); guest RAM 128-256 MiB. Disk support is deliberately out of scope for the PoCs (PRD non-goal).
<!-- SECTION:DESCRIPTION:END -->

## Acceptance Criteria
<!-- AC:BEGIN -->
- [x] #1 just recipe boots the guest under KVM with QEMU_BIN and serves transactions over virtio-net
- [x] #2 Checker's ID query against a running guest lists exactly the IDs acknowledged in that run
- [x] #3 QEMU command line has no block devices and is generated in one place and recorded in run artifacts
<!-- AC:END -->

## Implementation Plan

<!-- SECTION:PLAN:BEGIN -->
1. nix/guest.nix: kernel from tinyconfig + committed fragment (checked after merge), static busybox, static remus-guest init, uncompressed cpio; .#guest with guest-info (kernel release, sha256s).
2. crates/remus-guest: PID1, static IP from kernel cmdline env, serve via remus-wire; planted forget-seq for the biting test.
3. crates/remus-rig/src/qemu.rs: the one QEMU command-line generator (pure, unit tested: no block devices); rig boots QEMU per node on a tap in br0; artifacts: cmdline, QEMU version + resolved path, guest-info.
4. remus-harness ids: exact compare of client-log acks vs query records.
5. Scenario 'guest' + just recipe; e2e: QEMU_BIN guards, gitlink check, KVM smoke, guest smoke; budget recorded.
<!-- SECTION:PLAN:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0003: QEMU is pinned: v11.1.4 on local branch remus, machine pc-q35-11.1, -cpu IvyBridge-v2 (use ',enforce'), -accel kvm. Use $QEMU_BIN (default build/qemu/qemu-system-x86_64 from 'just qemu-build'; parity: 'just qemu-nix' then QEMU_BIN=result-qemu/bin/qemu-system-x86_64). 'nix build .#qemu' builds the qemu commit recorded in HEAD unless something outside qemu/ is dirty (PRD pitfall), so test uncommitted QEMU edits with qemu-build only. Build has KVM+TCG, slirp, replication, colo-proxy; no audio/GUI/docs/vhost/tools (qemu-img absent). Record 'just qemu-describe' in run artifacts.

forward-carried from TASK-0003 reviews (QA + MPED, GO): TASK-0004 is the first recipe to run QEMU_BIN, so close these here: (1) recipes using the default QEMU_BIN depend on qemu-build (no-op build is cheap); (2) e2e fails unless git -C qemu rev-parse HEAD == git rev-parse :qemu and qemu/ has no tracked changes, so the gate tests the QEMU being committed; (3) validate QEMU_BIN is non-empty and executable (QEMU_BIN= is accepted today); (4) run artifacts record "$QEMU_BIN" --version and readlink -f "$QEMU_BIN", not qemu-describe; (5) a cheap KVM smoke step in the gate (start pc-q35-11.1 -cpu IvyBridge-v2,enforce -accel kvm, query-kvm, quit) so a QEMU that builds but can't start fails the gate.

forward-carried from TASK-0006: guest server: depend on crates/remus-wire only (std, no deps, links statically). Use remus_wire::serve(listener, Arc<Mutex<Store>>) or serve_connection; it stores before ACK, answers QUERY on any connection, and verifies the TXN checksum. Store::summaries recomputes checksums from stored payloads, so a corrupted restore shows as checksum-mismatch. For AC2 use 'remus-harness query --server ADDR --node NAME --out FILE' and compare against the client log's ack lines. Spec: acceptance/FORMATS.md.

Gotchas found while bringing up the guest (all fixed at root):
- The initramfs has no /dev/null, only /dev/console (from the kernel's built-in initramfs, always unpacked before the external one). Rust Command::output() opens /dev/null for stdin, so the spawn failed with ENOENT that looked like 'busybox missing'. Init spawns ip with stdin inherited.
- busybox is static musl; musl if_nametoindex() opens an AF_UNIX socket, so with CONFIG_UNIX unset 'ip addr add ... dev eth0' says "can't find device 'eth0'" although eth0 exists ('ip link' lists it). The fragment enables CONFIG_UNIX.
- IPv6 was on by default under CONFIG_INET (plus a sit0 tunnel); turned off so the guest sends no RS/DAD/MLD frames into the captures.
- pkgsStatic.rustc is not in cache.nixos.org (would build rustc); the init is glibc static via -C target-feature=+crt-static with glibc.static, checked in the derivation (no NEEDED).

Landed in eba6f07 (acceptance/guest.expected, acceptance-only) and 57c49e7 (code).

Measured on this host (Xeon E5-2697 v2): QEMU start to the guest server listening is about 0.3-0.5 s; guest RAM 128 MiB. Guest kernel build about 2-3 min (reproducible: nix build --rebuild passes); warm just e2e under 1.5 min, the KVM smoke and guest VM selftest steps about 2 s together. Budget stays 10 min (Justfile); kernel and QEMU rebuilds are outside it.

AC evidence: AC1 just guest-run (boots $REMUS_GUEST with $QEMU_BIN under -accel kvm in the rig; client in the client namespace sends 50 TXNs over virtio-net/tap/bridge; captures show the VM's MAC on its node's uplink). AC2: remus-harness ids gives ids-match on the honest guest; the planted guest (remus_forget_seq=17) gives exactly missing-id <nonce>:17; expectations in acceptance/guest.expected; tests/ids_cli.rs covers missing, extra, no acks, failed query, bad evidence, not-done client log. AC3: qemu.rs is the only generator, unit test asserts no block options/devices and the pinned values; KVM smoke asserts query-block is empty on the machine args; vm-<node>/qemu.cmdline records the exact argv (resolved binary) and qemu/guest identity files sit in the run dir.

Forward-carried TASK-0003 items closed: qemu-bin builds the default QEMU_BIN; qemu-gitlink-check (qemu/ HEAD == staged gitlink, no tracked edits; shown to fail via a scratch GIT_INDEX_FILE); remus-rig refuses empty/missing/non-executable QEMU_BIN; artifacts record readlink -f and --version; KVM smoke is the first selftest step. e2e also refuses a non-default QEMU_BIN/REMUS_GUEST (QA review: an override let the gate test a binary other than the committed QEMU).

Reviews (QA + MPED, no gate-breaking findings). Fixed: reproducible kernel (KBUILD_BUILD_*), planted expectation moved into acceptance/, ids INVALID on zero acks or a client log not ended done, honest run asserted free of the planted bug, guest-info hashes checked against the files booted, readelf failure no longer passes the static check, resolved QEMU path in qemu.cmdline, fresh guest must hold only this run's nonce, stale timings dropped from the Justfile. Deferred to TASK-0034 (hardening): shared boot-contract definition, exact forget, golden argv + runtime query-block, smoke pipe reading. Not done, by design: QMP socket and -incoming start for VMs (forward-carried to TASK-0018/0019).

Known limits: q35 always has its ICH9 AHCI controller (no drive attached; the guest kernel has no block layer). The serial console goes to a file in the run dir: an output path outside any checkpoint gate (fine for the PoCs, listed in PRD non-goals as a later contract). kvmclock is enabled in the guest (CONFIG_KVM_GUEST).
<!-- SECTION:NOTES:END -->

## Final Summary

<!-- SECTION:FINAL_SUMMARY:BEGIN -->
RAM-only x86-64 q35 guest (.#guest: reproducible tinyconfig 6.18 kernel, no block layer; static busybox + static remus-guest init) boots under KVM in the rig with the one generated QEMU command line, serves transactions over virtio-net, and remus-harness ids proves the query lists exactly the acknowledged IDs; a planted forgetful guest is caught naming the ID. Gate: gitlink check, QEMU_BIN guards, KVM smoke, guest scenario in just e2e. Commits eba6f07, 57c49e7. Hardening deferred to TASK-0034.
<!-- SECTION:FINAL_SUMMARY:END -->
