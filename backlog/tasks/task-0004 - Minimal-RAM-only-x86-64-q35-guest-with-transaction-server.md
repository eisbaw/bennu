---
id: TASK-0004
title: Minimal RAM-only x86-64 q35 guest with transaction server
status: To Do
assignee: []
created_date: '2026-12-12T22:35:03Z'
updated_date: '2026-12-13T01:03:47Z'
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
- [ ] #1 just recipe boots the guest under KVM with QEMU_BIN and serves transactions over virtio-net
- [ ] #2 Checker's ID query against a running guest lists exactly the IDs acknowledged in that run
- [ ] #3 QEMU command line has no block devices and is generated in one place and recorded in run artifacts
<!-- AC:END -->

## Implementation Notes

<!-- SECTION:NOTES:BEGIN -->
forward-carried from TASK-0003: QEMU is pinned: v11.1.4 on local branch remus, machine pc-q35-11.1, -cpu IvyBridge-v2 (use ',enforce'), -accel kvm. Use $QEMU_BIN (default build/qemu/qemu-system-x86_64 from 'just qemu-build'; parity: 'just qemu-nix' then QEMU_BIN=result-qemu/bin/qemu-system-x86_64). 'nix build .#qemu' builds the qemu commit recorded in HEAD unless something outside qemu/ is dirty (PRD pitfall), so test uncommitted QEMU edits with qemu-build only. Build has KVM+TCG, slirp, replication, colo-proxy; no audio/GUI/docs/vhost/tools (qemu-img absent). Record 'just qemu-describe' in run artifacts.

forward-carried from TASK-0003 reviews (QA + MPED, GO): TASK-0004 is the first recipe to run QEMU_BIN, so close these here: (1) recipes using the default QEMU_BIN depend on qemu-build (no-op build is cheap); (2) e2e fails unless git -C qemu rev-parse HEAD == git rev-parse :qemu and qemu/ has no tracked changes, so the gate tests the QEMU being committed; (3) validate QEMU_BIN is non-empty and executable (QEMU_BIN= is accepted today); (4) run artifacts record "$QEMU_BIN" --version and readlink -f "$QEMU_BIN", not qemu-describe; (5) a cheap KVM smoke step in the gate (start pc-q35-11.1 -cpu IvyBridge-v2,enforce -accel kvm, query-kvm, quit) so a QEMU that builds but can't start fails the gate.

forward-carried from TASK-0006: guest server: depend on crates/remus-wire only (std, no deps, links statically). Use remus_wire::serve(listener, Arc<Mutex<Store>>) or serve_connection; it stores before ACK, answers QUERY on any connection, and verifies the TXN checksum. Store::summaries recomputes checksums from stored payloads, so a corrupted restore shows as checksum-mismatch. For AC2 use 'remus-harness query --server ADDR --node NAME --out FILE' and compare against the client log's ack lines. Spec: acceptance/FORMATS.md.
<!-- SECTION:NOTES:END -->
