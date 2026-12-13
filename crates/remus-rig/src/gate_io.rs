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
//! Two drivers: `tc` process spawns (the rig, from outside the namespace,
//! about 4 ms per call) and a persistent rtnetlink socket ([`Rtnl`], the
//! supervisor, from inside it), chosen at attach.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use remus_harness::gate::{self as oracle, GateEvent, GateLog, Mark};
use remus_harness::text::now_ns;

use crate::gate::{self, Plug, Stats};
use crate::netlink::{PlugAction, Rtnl};
use crate::rig::Result;
use crate::topology as topo;

pub struct Gate {
    node: String,
    plug: Plug,
    log: File,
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
}

impl Driver {
    /// The netlink driver for the gated device of this namespace.
    pub fn netlink() -> Result<Driver> {
        Rtnl::open(topo::Segment::Up.name()).map(Driver::Netlink)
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
            log: OpenOptions::new()
                .append(true)
                .create_new(true)
                .open(log)
                .map_err(|e| format!("{}: {e}", log.display()))?,
            driver: Driver::Tc(enter),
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
            log: OpenOptions::new()
                .append(true)
                .open(log)
                .map_err(|e| format!("{}: {e}", log.display()))?,
            driver,
        })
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
    /// [`Gate::block`] closes.
    pub fn filling(&self) -> u64 {
        self.plug.filling()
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

    /// Release `epoch`, which must be in flight (`plug release`). Logged
    /// before the kernel is told. Fails if the gate has dropped any frame.
    pub fn release(&mut self, epoch: u64) -> Result<()> {
        self.plug.release(epoch)?;
        self.append(|t| GateEvent::Epoch {
            t,
            mark: Mark::Release,
            epoch,
        })?;
        self.change(PlugAction::ReleaseOne)?;
        self.check_drops()
    }

    /// Open the gate for good (`plug release_indefinite`): everything held
    /// leaves. Logged before the kernel is told. Fails on any dropped frame.
    pub fn open(&mut self) -> Result<()> {
        self.plug.open();
        self.append(|t| GateEvent::Open { t })?;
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
