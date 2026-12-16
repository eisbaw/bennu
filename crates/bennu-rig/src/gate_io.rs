//! The output gate's IO: `sch_plug` on the gated node's uplink and the
//! `gate.log` it appends to. The bookkeeping is [`gate::Plug`] (pure).
//!
//! Two users: the rig installs the gate (entering the node's namespace with
//! `nsenter`), and for a checkpoint run hands it to the supervisor, which
//! runs inside that namespace and drives the epochs. One writer at a time:
//! after [`Gate::attach`] only the supervisor touches the gate, and
//! `attach` refuses a log that already has epochs, so a fresh [`Plug`]
//! matches the kernel's plug.
//!
//! Drivers of `sch_plug`: `tc` process spawns (the rig, from outside the
//! namespace, about 4 ms per call) and a persistent rtnetlink socket
//! ([`Rtnl`], the supervisor, from inside it), chosen at attach.
//!
//! Or the gate is QEMU's (`filter-bennu`, PRD open decision 1): an
//! epoch-tagged queue on the guest's netdev. The rig installs it with
//! [`Gate::install_queue`]: `sch_plug` stays on the uplink only to
//! observe (opened for good at once, it never blocks), and `filter-dump`
//! records every guest frame before the queue (the gate oracle's emitter
//! capture). The supervisor drives it on QEMU's gate monitor
//! ([`Driver::Queue`]): `x-bennu-cut` closes epochs, `x-bennu-release`
//! releases them, `X_BENNU_OUTPUT_HELD` says an epoch holds output.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use bennu_harness::gate::{self as oracle, GateEvent, GateLog, Mark};
use bennu_harness::text::now_ns;

use crate::evlog::Sink;
use crate::gate::{self, Plug, Stats};
use crate::netlink::{PlugAction, Rtnl};
use crate::qmp::{self, Qmp};
use crate::rig::Result;
use crate::topology as topo;

pub struct Gate {
    node: String,
    plug: Plug,
    log: Sink,
    driver: Driver,
}

/// How the gate talks to the kernel.
pub enum Driver {
    /// `tc` processes, through an argv prefix that runs a command in the
    /// node's network namespace: `nsenter -t PID -n --` from the rig,
    /// empty from inside it.
    Tc(Vec<String>),
    /// One rtnetlink socket in this process's namespace (the caller runs
    /// inside the node's).
    Netlink(Rtnl),
    /// QEMU's `filter-bennu`, on the gate's own QMP connection (which
    /// keeps events). QEMU counts the epochs; `filling` is the one it
    /// last said fills (`x-bennu-queue` at connect, then each cut's
    /// `queue-epoch` + 1; only a cut advances it).
    Queue { qmp: Qmp, filling: u64 },
    /// The rig's handle on a node gated by `filter-bennu`: `sch_plug` only
    /// observes, so every gate operation is refused.
    Observer,
}

/// What `filter-bennu` holds (`x-bennu-queue`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueState {
    /// The filling epoch.
    pub epoch: u64,
    pub released: u64,
    pub held_packets: u64,
    /// Of those, packets of the filling epoch.
    pub filling_packets: u64,
    pub held_bytes: u64,
    /// The tail-drop bound and what it dropped (filter-bennu's
    /// `max-held-bytes`).
    pub max_held_bytes: u64,
    pub dropped_packets: u64,
}

impl QueueState {
    /// From an `x-bennu-queue` reply. Pure.
    pub fn parse(reply: &str) -> Result<QueueState> {
        let n = |k: &str| qmp::field_u64(reply, k);
        if n("filters")? == 0 {
            return Err(format!("x-bennu-queue: no filter-bennu: {reply}"));
        }
        Ok(QueueState {
            epoch: n("epoch")?,
            released: n("released")?,
            held_packets: n("held-packets")?,
            filling_packets: n("filling-packets")?,
            held_bytes: n("held-bytes")?,
            max_held_bytes: n("max-held-bytes")?,
            dropped_packets: n("dropped-packets")?,
        })
    }
}

/// The epoch of an `X_BENNU_OUTPUT_HELD` event line, `None` for any other
/// event. Pure.
pub fn held_event_epoch(event: &str) -> Result<Option<u64>> {
    if qmp::field(event, "event")? != "X_BENNU_OUTPUT_HELD" {
        return Ok(None);
    }
    qmp::field_u64(event, "epoch").map(Some)
}

impl Driver {
    /// The netlink driver for the gated device of this namespace.
    pub fn netlink() -> Result<Driver> {
        Rtnl::open(topo::Segment::Up.name()).map(Driver::Netlink)
    }

    /// The queue driver on `vm_dir`'s gate monitor; `events`: keep its
    /// events for [`Gate::held_event`] (else they are skipped).
    pub fn queue(vm_dir: &Path, events: bool) -> Result<Driver> {
        let mut q = Qmp::connect(
            vm_dir,
            qmp::GATE_SOCKET,
            &vm_dir.join("gate-qmp.log"),
            "gate QMP",
        )?;
        if events {
            q.keep_events();
        }
        // The queue may have closed epochs for an earlier supervisor of
        // the same QEMU (TASK-0134).
        let filling = QueueState::parse(&q.execute(r#"{"execute": "x-bennu-queue"}"#)?)?.epoch;
        Ok(Driver::Queue { qmp: q, filling })
    }
}

impl Gate {
    /// Install sch_plug as the root qdisc of `node`'s uplink with a byte
    /// limit, and create `log` with its header and the install event. The
    /// plug starts blocked. Returns the gate and the install stamp.
    pub fn install(node: &str, limit: u64, log: &Path, enter: Vec<String>) -> Result<(Gate, u64)> {
        // The qdisc first: a failed install leaves no gate.log behind.
        tc(
            node,
            &enter,
            &gate::install_argv(topo::Segment::Up.name(), limit),
        )?;
        let mut g = Gate {
            node: node.to_string(),
            plug: Plug::default(),
            log: Sink::create_new(log)?,
            driver: Driver::Tc(enter),
        };
        g.log
            .write_all(oracle::log_header(node, limit).as_bytes())
            .map_err(|e| format!("{}: {e}", log.display()))?;
        let t = g.append(|t| GateEvent::Install { t })?;
        Ok((g, t))
    }

    /// Gate `node` with QEMU's queue: install `sch_plug` on its uplink and
    /// open it for good at once (it only observes), then `add_filters`
    /// (the rig adds `filter-dump`, and `filter-bennu` switched off, over
    /// QMP: it passes frames until [`Gate::hold`]), then
    /// create `log`. The install stamp is taken once the queue is in place.
    /// Returns an observer handle and the stamp.
    pub fn install_queue(
        node: &str,
        limit: u64,
        log: &Path,
        enter: Vec<String>,
        add_filters: impl FnOnce() -> Result<()>,
    ) -> Result<(Gate, u64)> {
        let up = topo::Segment::Up.name();
        tc(node, &enter, &gate::install_argv(up, limit))?;
        tc(node, &enter, &gate::change_argv(up, "release_indefinite"))?;
        add_filters()?;
        Gate::queue_log(node, limit, log)
    }

    /// A new `log` (header and install event) for the queue already on
    /// `node`, and an observer handle: how [`Gate::install_queue`] ends,
    /// and how a later supervisor of the same QEMU gets a log of its own
    /// to attach to (TASK-0134). Returns the handle and the stamp.
    pub fn queue_log(node: &str, limit: u64, log: &Path) -> Result<(Gate, u64)> {
        let mut g = Gate {
            node: node.to_string(),
            plug: Plug::default(),
            log: Sink::create_new(log)?,
            driver: Driver::Observer,
        };
        g.log
            .write_all(oracle::log_header(node, limit).as_bytes())
            .map_err(|e| format!("{}: {e}", log.display()))?;
        let t = g.append(|t| GateEvent::Install { t })?;
        Ok((g, t))
    }

    /// Take over an installed gate whose `log` holds only its install:
    /// nobody has blocked or released yet. Anything else is refused.
    pub fn attach(log: &Path, driver: Driver) -> Result<Gate> {
        let text = fs::read_to_string(log).map_err(|e| format!("{}: {e}", log.display()))?;
        let parsed = GateLog::parse(&text, &log.to_string_lossy()).map_err(|e| e.to_string())?;
        if !matches!(parsed.events.as_slice(), [(_, GateEvent::Install { .. })]) {
            return Err(format!(
                "{}: attach wants a gate with only its install logged, found {} event(s)",
                log.display(),
                parsed.events.len()
            ));
        }
        Ok(Gate {
            node: parsed.node,
            plug: Plug::default(),
            log: Sink::append(log)?,
            driver,
        })
    }

    /// The node agent's supervisor (TASK-0164): QEMU's queue, installed by
    /// the node, and a `log` this supervisor creates (header and install
    /// event) instead of reading one back.
    pub fn create_queue(node: &str, limit: u64, log: &Path, driver: Driver) -> Result<Gate> {
        if !matches!(driver, Driver::Queue { .. }) {
            return Err(format!(
                "{}: create_queue wants the queue driver",
                log.display()
            ));
        }
        let mut g = Gate {
            node: node.to_string(),
            plug: Plug::default(),
            log: Sink::create_new(log)?,
            driver,
        };
        g.log
            .write_all(oracle::log_header(node, limit).as_bytes())
            .map_err(|e| format!("{}: {e}", log.display()))?;
        g.append(|t| GateEvent::Install { t })?;
        Ok(g)
    }

    /// `tc qdisc change ... plug <op>`, or its netlink equivalent.
    fn change(&mut self, action: PlugAction) -> Result<()> {
        let node = &self.node;
        match &mut self.driver {
            Driver::Tc(enter) => {
                let op = match action {
                    PlugAction::Buffer => "block",
                    PlugAction::ReleaseOne => "release",
                    PlugAction::ReleaseIndefinite => "release_indefinite",
                };
                tc(
                    node,
                    enter,
                    &gate::change_argv(topo::Segment::Up.name(), op),
                )
                .map(drop)
            }
            Driver::Netlink(n) => n.change(action).map_err(|e| format!("gate on {node}: {e}")),
            Driver::Queue { .. } | Driver::Observer => Err(format!(
                "gate on {node}: {action:?} is a sch_plug operation; filter-bennu gates this node"
            )),
        }
    }

    /// PoC-G: keep up to `k` closed epochs unreleased, declared in the
    /// log as `inflight <k>` (right after install, so before any cut).
    /// Only behind the queue: sch_plug keeps one closed-epoch count. The
    /// supervisor's pipeline takes no cut while `k` are unacknowledged.
    pub fn set_in_flight(&mut self, k: u64) -> Result<()> {
        if k > 1 && !self.is_queue() {
            return Err(format!(
                "gate on {}: {k} epochs in flight need the in-QEMU queue",
                self.node
            ));
        }
        self.append(|t| GateEvent::InFlight { t, k }).map(drop)
    }

    /// Whether QEMU's queue is the gate (epochs are closed by the cut).
    pub fn is_queue(&self) -> bool {
        matches!(self.driver, Driver::Queue { .. })
    }

    /// The queue, installed passing (`status` off): switch it on, so it
    /// holds every frame from here on, and log `hold` once QEMU answered
    /// (a frame before the stamp may have passed). Called before the
    /// first protected cut: until a generation is committed nothing can
    /// fail over, so holding output protects nothing (TASK-0135).
    pub fn hold(&mut self) -> Result<u64> {
        // Also after an `open` (TASK-0138): re-protected, the queue holds
        // again from the filling epoch on.
        self.plug.reopen();
        self.queue()?.execute(
            r#"{"execute": "qom-set", "arguments": {"path": "/objects/bennu-gate", "property": "status", "value": "on"}}"#,
        )?;
        self.append(|t| GateEvent::Hold { t })
    }

    fn queue(&mut self) -> Result<&mut Qmp> {
        match &mut self.driver {
            Driver::Queue { qmp, .. } => Ok(qmp),
            _ => Err(format!("gate on {}: not the in-QEMU queue", self.node)),
        }
    }

    /// The queue: `x-bennu-cut` closed `epoch` (its `queue-epoch`); the
    /// next fills. Logged as `block`. The gate oracle judges the log, so
    /// an epoch named before the cut that is not this one shows there.
    pub fn closed_by_cut(&mut self, epoch: u64) -> Result<()> {
        let Driver::Queue { filling, .. } = &mut self.driver else {
            return Err(format!("gate on {}: not the in-QEMU queue", self.node));
        };
        *filling = epoch + 1;
        self.append(|t| GateEvent::Epoch {
            t,
            mark: Mark::Block,
            epoch,
        })
        .map(drop)
    }

    /// Whether the queue holds (`status` on).
    fn queue_holds(&mut self) -> Result<bool> {
        let r = self.queue()?.execute(
            r#"{"execute": "qom-get", "arguments": {"path": "/objects/bennu-gate", "property": "status"}}"#,
        )?;
        match crate::qmp::field(&r, "return")? {
            "on" => Ok(true),
            "off" => Ok(false),
            s => Err(format!("gate on {}: filter-bennu status {s:?}", self.node)),
        }
    }

    /// The queue's state (`x-bennu-queue`).
    pub fn queue_state(&mut self) -> Result<QueueState> {
        QueueState::parse(&self.queue()?.execute(r#"{"execute": "x-bennu-queue"}"#)?)
    }

    /// The queue: the epoch of the next `X_BENNU_OUTPUT_HELD`, waiting at
    /// most `timeout` (other events are skipped); `None` if none came.
    pub fn held_event(&mut self, timeout: std::time::Duration) -> Result<Option<u64>> {
        let deadline = std::time::Instant::now() + timeout;
        let q = self.queue()?;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match q.wait_event(left)? {
                None => return Ok(None),
                Some(ev) => {
                    if let Some(e) = held_event_epoch(&ev)? {
                        return Ok(Some(e));
                    }
                }
            }
        }
    }

    /// Frames held in the filling epoch, by the gate's own count (the
    /// plug's backlog, or the queue's filling packets).
    pub fn held_filling(&mut self) -> Result<u64> {
        if self.is_queue() {
            Ok(self.queue_state()?.filling_packets)
        } else {
            Ok(self.stats()?.backlog_pkts)
        }
    }

    /// Stamp a gate event now and append it to `gate.log`.
    fn append(&mut self, make: impl FnOnce(u64) -> GateEvent) -> Result<u64> {
        let t = now_ns();
        self.log
            .write_all(make(t).line().as_bytes())
            .and_then(|()| self.log.flush())
            .map_err(|e| format!("gate.log: {e}"))?;
        Ok(t)
    }

    /// Log a supervisor step (stop, cont, ack) of `epoch`; `block` and
    /// `release` are logged by [`Gate::block`] and [`Gate::release`].
    pub fn mark(&mut self, mark: Mark, epoch: u64) -> Result<u64> {
        self.append(|t| GateEvent::Epoch { t, mark, epoch })
    }

    /// The epoch frames are counted into now: the one the next
    /// [`Gate::block`] (or, behind the queue, the next cut) closes.
    pub fn filling(&self) -> u64 {
        match &self.driver {
            Driver::Queue { filling, .. } => *filling,
            _ => self.plug.filling(),
        }
    }

    /// Close the filling epoch (`plug block`) and return it. Refused while
    /// an epoch is in flight. Logged after the kernel took it.
    pub fn block(&mut self) -> Result<u64> {
        let epoch = self.plug.block()?;
        self.change(PlugAction::Buffer)?;
        self.append(|t| GateEvent::Epoch {
            t,
            mark: Mark::Block,
            epoch,
        })?;
        Ok(epoch)
    }

    /// Release `epoch`, which must be in flight (`plug release`), or every
    /// epoch up to it (`x-bennu-release`, which refuses an epoch not yet
    /// closed). Logged before the gate is told. Fails if the plug has
    /// dropped any frame (the queue never drops).
    pub fn release(&mut self, epoch: u64) -> Result<()> {
        self.release_planted(epoch, false)
    }

    /// [`Gate::release`]; `ahead` (the queue's planted bug): QEMU also
    /// releases the filling epoch, while the log says `release <epoch>`.
    pub fn release_planted(&mut self, epoch: u64, ahead: bool) -> Result<()> {
        if !self.is_queue() {
            self.plug.release(epoch)?;
        }
        self.append(|t| GateEvent::Epoch {
            t,
            mark: Mark::Release,
            epoch,
        })?;
        if self.is_queue() {
            let plant = if ahead {
                r#", "plant-ahead": true"#
            } else {
                ""
            };
            let cmd = format!(
                r#"{{"execute": "x-bennu-release", "arguments": {{"epoch": {epoch}{plant}}}}}"#
            );
            return self.queue()?.execute(&cmd).map(drop);
        }
        if ahead {
            return Err("gate: release-ahead is planted in the in-QEMU queue only".into());
        }
        self.change(PlugAction::ReleaseOne)?;
        self.check_drops()
    }

    /// Open the gate for good (`plug release_indefinite`): everything held
    /// leaves. Logged before the kernel is told. Fails on any dropped frame.
    /// A no-op on an open gate (a re-protection lost in its seed), and on
    /// a queue that passes already (lost before its first hold): the gate
    /// log has one `open` per held stretch that ends unprotected.
    /// The queue: switching off closes the filling epoch (QEMU's mode
    /// switch is an epoch boundary), so the filling epoch is read back.
    /// `same_epoch`: the planted old switch (`x-plant-same-epoch`).
    pub fn open(&mut self, same_epoch: bool) -> Result<()> {
        if self.plug.is_open() {
            return Ok(());
        }
        if self.is_queue() && !self.queue_holds()? {
            self.plug.open();
            return Ok(());
        }
        self.plug.open();
        self.append(|t| GateEvent::Open { t })?;
        if self.is_queue() {
            if crate::PLANTS && same_epoch {
                self.queue()?.execute(
                    r#"{"execute": "qom-set", "arguments": {"path": "/objects/bennu-gate", "property": "x-plant-same-epoch", "value": true}}"#,
                )?;
            }
            // filter-bennu switched off: every held frame leaves, in
            // order, and later output passes (unprotected, PRD decision 15).
            self.queue()?.execute(
                r#"{"execute": "qom-set", "arguments": {"path": "/objects/bennu-gate", "property": "status", "value": "off"}}"#,
            )?;
            let epoch = self.queue_state()?.epoch;
            if let Driver::Queue { filling, .. } = &mut self.driver {
                *filling = epoch;
            }
            return Ok(());
        }
        self.change(PlugAction::ReleaseIndefinite)?;
        self.check_drops()
    }

    /// The plug's counters.
    pub fn stats(&mut self) -> Result<Stats> {
        let node = &self.node;
        match &mut self.driver {
            Driver::Tc(enter) => tc(node, enter, &gate::stats_argv(topo::Segment::Up.name()))
                .and_then(|out| gate::parse_stats(&out)),
            Driver::Netlink(n) => n.stats(),
            Driver::Queue { .. } | Driver::Observer => {
                Err("plug stats: filter-bennu gates this node".to_string())
            }
        }
        .map_err(|e| format!("gate on {node}: {e}"))
    }

    fn check_drops(&mut self) -> Result<()> {
        let s = self.stats()?;
        if s.dropped > 0 {
            return Err(format!(
                "gate on {}: sch_plug dropped {} frame(s) at its limit: guest output lost ({s:?})",
                self.node, s.dropped
            ));
        }
        Ok(())
    }
}

/// Run `tc` (`argv`) in `node`'s namespace through the `enter` prefix.
fn tc(node: &str, enter: &[String], argv: &[String]) -> Result<String> {
    let full: Vec<&String> = enter.iter().chain(argv).collect();
    let line = || {
        full.iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let out = Command::new(full[0])
        .args(&full[1..])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("gate on {node}: {}: {e}", line()))?;
    if !out.status.success() {
        return Err(format!(
            "gate on {node}: '{}' failed ({}): {}",
            line(),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_queue_state() {
        let r = r#"{"return": {"filling-packets": 2, "held-bytes": 300, "held-packets": 5, "epoch": 7, "released": 5, "filters": 1, "max-held-bytes": 4194304, "dropped-packets": 3, "dropped-bytes": 4500}}"#;
        assert_eq!(
            QueueState::parse(r).unwrap(),
            QueueState {
                epoch: 7,
                released: 5,
                held_packets: 5,
                filling_packets: 2,
                held_bytes: 300,
                max_held_bytes: 4194304,
                dropped_packets: 3
            }
        );
        let none = r.replace(r#""filters": 1"#, r#""filters": 0"#);
        assert!(
            QueueState::parse(&none)
                .unwrap_err()
                .contains("no filter-bennu")
        );
    }

    #[test]
    fn picks_the_held_event() {
        let held = r#"{"timestamp": {"seconds": 1, "microseconds": 2}, "event": "X_BENNU_OUTPUT_HELD", "data": {"epoch": 9}}"#;
        assert_eq!(held_event_epoch(held), Ok(Some(9)));
        let stop = r#"{"timestamp": {"seconds": 1, "microseconds": 2}, "event": "STOP"}"#;
        assert_eq!(held_event_epoch(stop), Ok(None));
    }
}
