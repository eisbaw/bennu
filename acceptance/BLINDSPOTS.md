# Blind spots of the full-state oracle

State that no capture path of the oracles sees, or sees only through the
code under test (TASK-0007 AC5, TASK-0047). What backs each one is named;
"none" means nothing in the gate would notice a bug there.

The oracles: RAM by host-side read of the shared RAM file (independent of
QEMU's RAM save); non-shared RAM blocks by `pmemsave` or `/proc/<pid>/mem`
(`ramblocks.expected`); device state by QEMU's own vmstate save, parsed with
`analyze-migration.py`, compared at promotion (`devstate.ignore`).

| Blind spot | Why no path sees it | Backed by |
|---|---|---|
| Device state outside each device's vmstate (fields a device rebuilds in `post_load`, or never migrates) | The only device-state path is vmstate itself: a field missing on save is missing on both sides of the compare | Guest-visible checks: the journey's acks and ID query, the reboot journey |
| A vmstate save bug common to primary and standby | Both sides are produced by the same QEMU save code | none |
| `mc146818rtc/cmos_data` beyond the clock registers | Ignore-listed as one field (128 bytes); the clock bytes change on every save | none (hardening: compare all but the clock bytes) |
| `globalstate` runstate | Ignore-listed: the cut records `running` on purpose | The promotion's explicit `cont` |
| KVM in-kernel state QEMU does not save: TSC offset and scaling (only `env.tsc` is saved), the host clocksource behind kvmclock, halt polling | Not exposed to QEMU's vmstate | kvmclock and `env.tsc` compared; guest timer continuity is not checked |
| The kvmclock page in guest RAM after a device-state load | The load writes it (0x198a000 on the reference guest); RAM is compared before the load | The device-state compare of `kvmclock/clock` |
| QEMU-internal state with no vmstate: timers and bottom halves pending at the cut, chardev backends (console file position), tap offloads, migration parameters and capabilities | Not guest state in QEMU's model; never saved | Journeys only (a lost timer shows as lost liveness at best) |
| Host network state: tap queues, frames held in `sch_plug` or in QEMU's `filter-remus` queue, the switch's MAC table | Outside the VM | Gate oracle (egress capture) and the journey verdict |
| PoC-A2's non-shared RAM blocks | Shipped in the stock stream's RAM section, which the device-state compare skips; the ROM oracle runs for PoC-C only | The guest boots on the primary only; no reboot journey for A2 |
| Device state at cuts other than the promoted one | Compared at promotion only (`migrate-incoming` is once per process) | Transport check (stream equals the kept copy) in the oracle runs |
| Disk | No disks in the PoCs | Out of scope until disks are |
