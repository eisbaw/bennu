# Prior art: mechanisms to borrow, traps to avoid

Scope: the project follows the PRD design. Prior art is mined for mechanisms and
pitfalls only, never adopted as the direction.

Sources were read at QEMU `v11.2.0-rc4` (2026-12). Marks: **[V]** verified in code,
docs or list posts; **[S]** secondary source; **[R]** recollection, unchecked.
Unverified claims also go to `hyp`.

## QEMU COLO

- **Status.** Deprecation proposed 2026-01 after it broke unnoticed in 10.0/10.1
  [V](https://mail-archive.com/qemu-devel@nongnu.org/msg1161982.html); rescued by
  Lukas Straub, who became migration/replication maintainer, added a qtest and
  multifd support in 2026-03 [V]. `x-colo`, `x-checkpoint-delay` still unstable.
  Expect churn.
- **Design.** Both VMs run; `colo-compare` releases primary output when it matches
  the secondary, else forces a checkpoint; periodic fallback `x-checkpoint-delay`.
  [docs](https://gitlab.com/qemu-project/qemu/-/blob/v11.2.0-rc4/docs/system/qemu-colo.rst)
- **Paused secondary: not supported.** `colo_process_incoming_thread` calls
  `vm_start()` unconditionally and every checkpoint ends with `vm_start()` [V,
  code reading; not yet tested].
- **Borrow: cut order** (`colo_do_checkpoint_transaction`): stop VM → save device
  state into an in-memory buffer → *then* final dirty sync → stream RAM → device
  blob. Device save can dirty RAM, so dirty sync goes last (KVM docs agree) [V].
- **Borrow: receiver staging.** Pages land in a shadow `colo_cache` + bitmap,
  device state buffered whole; after the full checkpoint: `qemu_system_reset()`,
  `colo_flush_ram_cache()`, `qemu_load_device_state`. A `vmstate_loading` flag
  defers failover arriving mid-load [V]. Close to our invariant 3.
- **Avoid:** primary stays stopped through transfer *and* remote load (pause =
  network + apply); packets released on "received" not "loaded"; no per-epoch
  packet tagging; 2x RAM on standby; lockstep proxy machinery useless to us.

## Micro-checkpointing (MC), IBM, 2013-2014

- "Live migration that never ends": pause, copy dirty memory to a **local staging
  area** of reusable slabs, resume, transmit. Output via netlink `plug` qdisc on
  an IFB fed from the tap, two epoch buffers released on ACK. No disk support.
  [design doc](https://lists.gnu.org/archive/html/qemu-devel/2014-02/msg03043.html) [V]
- Never merged; review objected to qdisc/libnl dependency and failure detection;
  author left [V/R].
- **Borrow:** copy-to-staging-then-resume (our stage 2), slab reuse, two-epoch
  output buffer. **Avoid:** host netlink/tc and RDMA coupling inside QEMU.

## Kemari (NTT), 2009-2011

- Event-driven: trap outgoing net/disk I/O, sync state before releasing it,
  replay the captured event on failover [V].
- Rejected upstream as cross-cutting per-device hooks
  [review](https://lists.gnu.org/archive/html/qemu-devel/2010-11/msg02576.html) [V].
- **Borrow:** "checkpoint only when output is about to leave" (cf. TASK-0020
  output-triggered policy). **Avoid:** per-device hooks; one choke point only.

## `filter-buffer` netfilter

- Added 2015 for MC/Remus-like FT
  [7dbb11c8](https://gitlab.com/qemu-project/qemu/-/commit/7dbb11c84f25e20301b47a77102db00d68a2c4a4).
- **Not usable as our gate** [V]: timer release only on `QEMU_CLOCK_VIRTUAL`
  (stops while paused); only external trigger is `status=off` which flushes
  everything including post-cut packets; no epochs; drops packets; unbounded.
- **Borrow:** the netfilter attach point (tx, before TAP) and `NetQueue`; write
  an epoch-tagged gate: release ≤E on ACK, never purge, bounded, backpressure
  via `sent_cb`. Netfilters refuse vhost (fits non-goals).

## Linux `sch_plug` qdisc

- Built for Remus: `buffer` inserts epoch boundary, `release_one` releases the
  oldest; guest TX is host ingress on the tap, so redirect to IFB and plug that
  [V](https://raw.githubusercontent.com/torvalds/linux/master/net/sched/sch_plug.c).
- **Traps** [V]: only one epoch in flight is tracked correctly (a second `buffer`
  before `release_one` breaks boundaries); over-limit packets dropped; Xen's
  example filter matches `proto ip` only (ARP/IPv6 bypass).
- **Use:** cheap external output gate for the stage-1 PoC and a cross-check
  oracle for our in-QEMU gate. Strictly one epoch in flight; match all protocols.

## Block `replication` and dirty bitmaps (disk; out of PoC scope)

- `replication`: writes stream to the secondary immediately, with copy-before-
  write originals in a hidden disk as an undo log; failover commits [V]. Standby
  disk runs *ahead* of the committed generation; needs NBD/quorum.
- Block dirty bitmaps: configurable granularity, atomic swap via QMP
  `transaction`, `copy-before-write` + `snapshot-access` fleecing for a
  point-in-time read while the guest runs [V]. Maps onto stage 2 disk blocks.

## Other

- **Remus** (Xen, NSDI'08): copy-on-pause, async send, `sch_plug`, ~25 ms epochs [R].
- **VMware FT**: moved from record/replay lockstep to continuous fast checkpointing
  for SMP [S].
- **Tardigrade** (NSDI 2015): Remus for lightweight VMs; latency tracks capture +
  dissemination time [S].
- **Phantasy** (IEEE TC 2018): Intel PML dirty tracking + RDMA prefetch [S].
- **HERE** (Middleware'23): adaptive checkpoint interval by load [S].
- **NiLiCon / HyCoR**: Remus for containers via CRIU; needed kernel changes; TCP
  kept via socket repair [S].

## Capture-cost building blocks

- **Background snapshot** (userfaultfd WP, 2021): one-shot full image, no deltas;
  incompatible with many migration capabilities. Reference for stage 3 only [V].
- **Dirty bitmap** (`KVM_GET/CLEAR_DIRTY_LOG`, manual protect) vs **dirty ring**
  (`-accel kvm,dirty-ring-size=N`, off by default) [V]. Ring caveats: entries
  may sit in CPU buffers until vCPU exit (our cut parks vCPUs);
  `KVM_RESET_DIRTY_RINGS` before reading pages; non-vCPU writes need
  `KVM_CAP_DIRTY_LOG_RING_WITH_BITMAP`, harvested by QEMU only at last stage, so
  every cut must be a "last stage". QEMU's own DMA writes are marked in QEMU's
  bitmap (`invalidate_and_set_dirty`), not KVM's.

## Implications for the PRD design

1. **Cut:** park vCPUs → drain I/O → device state to memory → final dirty sync
   (ring reset before read; include QEMU bitmap) → copy dirty pages to staging
   batch → swap bitmap → resume → send.
2. **Receiver:** stage RAM + device blob separately; publish when complete
   (reset, apply RAM, load devices); parent/generation checks; ACK *after*
   publication; patch out unconditional `vm_start()` if reusing COLO code.
3. **Output gate:** own epoch-tagged netfilter; `sch_plug` + IFB as PoC gate and
   oracle.
4. **Traps:** per-device hooks; host netlink/RDMA coupling; silent breakage without
   CI; non-vCPU writes missing the ring; dirty sync before device save.
5. Borrow code into our fork rather than depending on COLO's unstable interfaces.

Gaps: no primary source for why MC was abandoned; Phantasy/HERE/NiLiCon read
only at abstract level; paused-secondary conclusion is from code reading, not a
test.
