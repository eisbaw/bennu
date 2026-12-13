//! The output gate's IO: `tc` on the gated node's uplink and the
//! `gate.log` it appends to. The bookkeeping is [`gate::Plug`] (pure).
//!
//! Two users: the rig installs the gate (entering the node's namespace with
//! `nsenter`), and for a checkpoint run hands it to the supervisor, which
//! runs inside that namespace and drives the epochs. One writer at a time:
//! after [`Gate::attach`] only the supervisor touches the gate, and
//! `attach` refuses a log that already has epochs, so a fresh [`Plug`]
//! matches the kernel's plug.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use remus_harness::gate::{self as oracle, GateEvent, GateLog, Mark};
use remus_harness::text::now_ns;

use crate::gate::{self, Plug, Stats};
use crate::rig::Result;
use crate::topology as topo;

pub struct Gate {
    node: String,
    plug: Plug,
    log: File,
    /// argv prefix that runs a command in the node's network namespace:
    /// `nsenter -t PID -n --` from the rig, empty from inside it.
    enter: Vec<String>,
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
            enter,
        };
        g.log
            .write_all(oracle::log_header(node, limit).as_bytes())
            .map_err(|e| format!("{}: {e}", log.display()))?;
        let t = g.append(|t| GateEvent::Install { t })?;
        Ok((g, t))
    }

    /// Take over an installed gate whose `log` holds only its install:
    /// nobody has blocked or released yet. Anything else is refused.
    pub fn attach(log: &Path, enter: Vec<String>) -> Result<Gate> {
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
            enter,
        })
    }

    fn tc(&self, argv: &[String]) -> Result<String> {
        tc(&self.node, &self.enter, argv)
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
    /// an epoch is in flight. Logged after `tc` returned.
    pub fn block(&mut self) -> Result<u64> {
        let epoch = self.plug.block()?;
        self.tc(&gate::change_argv(topo::Segment::Up.name(), "block"))?;
        self.append(|t| GateEvent::Epoch {
            t,
            mark: Mark::Block,
            epoch,
        })?;
        Ok(epoch)
    }

    /// Release `epoch`, which must be in flight (`plug release`). Logged
    /// before `tc` runs. Fails if the gate has dropped any frame.
    pub fn release(&mut self, epoch: u64) -> Result<()> {
        self.plug.release(epoch)?;
        self.append(|t| GateEvent::Epoch {
            t,
            mark: Mark::Release,
            epoch,
        })?;
        self.tc(&gate::change_argv(topo::Segment::Up.name(), "release"))?;
        self.check_drops()
    }

    /// Open the gate for good (`plug release_indefinite`): everything held
    /// leaves. Logged before `tc` runs. Fails on any dropped frame.
    pub fn open(&mut self) -> Result<()> {
        self.plug.open();
        self.append(|t| GateEvent::Open { t })?;
        self.tc(&gate::change_argv(
            topo::Segment::Up.name(),
            "release_indefinite",
        ))?;
        self.check_drops()
    }

    /// The plug's counters.
    pub fn stats(&mut self) -> Result<Stats> {
        let out = self.tc(&gate::stats_argv(topo::Segment::Up.name()))?;
        gate::parse_stats(&out).map_err(|e| format!("gate on {}: {e}", self.node))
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
