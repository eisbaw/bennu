//! Output gate driver, pure part: Linux `sch_plug` as the root qdisc of a
//! node's uplink, driven by `tc qdisc change ... plug block|release`.
//! The IO (running `tc`, writing `gate.log`) is in `rig.rs`.
//!
//! sch_plug facts the driver relies on (measured on the rig by scenario
//! `gate-kernel`, see hyp H-8cd0aef7):
//! - It starts blocked; every frame enqueued counts into the current epoch.
//! - `block` (TCQ_PLUG_BUFFER) closes the current epoch; `release`
//!   (TCQ_PLUG_RELEASE_ONE) lets out as many packets as the last closed
//!   epoch counted. It keeps one closed-epoch count only: a second `block`
//!   before `release` overwrites it, and the next release lets out the
//!   wrong number of packets. Hence strictly one epoch in flight.
//! - A frame over the byte limit is dropped, not queued and not counted.
//!   The driver sets the limit explicitly and fails on any drop.
//!
//! The qdisc is on the node-side uplink, so every guest frame of every
//! protocol (ARP, IPv4, anything) passes it; no classifier can let one
//! bypass it. The replication and witness links are separate veths.

use std::collections::VecDeque;

/// Byte limit of the gate: room for two epochs (one in flight, one
/// filling) of the PoC workloads with a wide margin. sch_plug's default
/// is txqueuelen * MTU, which depends on the device.
pub const LIMIT_BYTES: u64 = 4 << 20;

/// Epoch bookkeeping of one gate: which epoch is filling, which are closed
/// and awaiting release, oldest first. Enforces at most `max` in flight:
/// one for sch_plug; up to K for the in-QEMU queue (PoC-G), whose
/// release lets out every epoch up to the one named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plug {
    /// The epoch frames are currently counted into (starts at 1).
    filling: u64,
    /// The closed epochs awaiting their release, oldest first.
    in_flight: VecDeque<u64>,
    max: usize,
    /// Opened for good (`release_indefinite`): no more epochs.
    open: bool,
}

impl Default for Plug {
    fn default() -> Self {
        Plug {
            filling: 1,
            in_flight: VecDeque::new(),
            max: 1,
            open: false,
        }
    }
}

impl Plug {
    /// A plug whose filling epoch is `e`: a queue that closed epochs for
    /// an earlier supervisor (TASK-0134).
    pub fn starting_at(e: u64) -> Plug {
        Plug {
            filling: e.max(1),
            ..Plug::default()
        }
    }

    /// Allow up to `k` closed epochs in flight (at least one).
    pub fn set_max(&mut self, k: usize) {
        self.max = k.max(1);
    }

    /// Close the filling epoch. Refused while `max` are in flight
    /// (sch_plug would lose its boundary) or after the gate was opened.
    pub fn block(&mut self) -> Result<u64, String> {
        if self.open {
            return Err("gate: block after open".into());
        }
        if self.in_flight.len() >= self.max
            && let Some(e) = self.in_flight.front()
        {
            return Err(format!(
                "gate: block of epoch {} refused: epoch {e} is still in flight ({} at most)",
                self.filling, self.max
            ));
        }
        let e = self.filling;
        self.in_flight.push_back(e);
        self.filling += 1;
        Ok(e)
    }

    /// Release epoch `e`, which must be the oldest in flight.
    pub fn release(&mut self, e: u64) -> Result<(), String> {
        match self.in_flight.front() {
            Some(&f) if f == e => {
                self.in_flight.pop_front();
                Ok(())
            }
            Some(f) => Err(format!(
                "gate: release of epoch {e}, but epoch {f} is in flight"
            )),
            None => Err(format!(
                "gate: release of epoch {e}, but no epoch is in flight"
            )),
        }
    }

    /// Open the gate for good (`release_indefinite`).
    pub fn open(&mut self) {
        self.open = true;
        self.in_flight.clear();
    }

    /// Hold again after an open (TASK-0138, the queue re-protected): the
    /// filling epoch is the next to close.
    pub fn reopen(&mut self) {
        self.open = false;
    }

    pub fn filling(&self) -> u64 {
        self.filling
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The oldest closed epoch awaiting its release.
    pub fn in_flight(&self) -> Option<u64> {
        self.in_flight.front().copied()
    }
}

/// `tc` argv for a gate on `dev`.
pub fn install_argv(dev: &str, limit: u64) -> Vec<String> {
    let mut v = qdisc("add", dev);
    v.extend(["limit".to_string(), limit.to_string()]);
    v
}

pub fn change_argv(dev: &str, op: &str) -> Vec<String> {
    let mut v = qdisc("change", dev);
    v.push(op.to_string());
    v
}

pub fn stats_argv(dev: &str) -> Vec<String> {
    ["tc", "-s", "qdisc", "show", "dev", dev]
        .map(String::from)
        .to_vec()
}

fn qdisc(verb: &str, dev: &str) -> Vec<String> {
    ["tc", "qdisc", verb, "dev", dev, "root", "plug"]
        .map(String::from)
        .to_vec()
}

/// Counters of the plug qdisc from `tc -s qdisc show`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    pub sent_pkts: u64,
    pub dropped: u64,
    pub backlog_bytes: u64,
    pub backlog_pkts: u64,
}

/// Parse the plug's stats. Fails unless the root qdisc is a plug, so a
/// gate that was replaced or never installed is not read as empty.
///
/// ```text
/// qdisc plug 81eb: root refcnt 49
///  Sent 1042 bytes 1 pkt (dropped 7, overlimits 0 requeues 0)
///  backlog 3126b 3p requeues 0
/// ```
pub fn parse_stats(out: &str) -> Result<Stats, String> {
    if !out.trim_start().starts_with("qdisc plug ") {
        return Err(format!("root qdisc is not a plug: {}", out.trim()));
    }
    let words: Vec<&str> = out
        .split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')')
        .filter(|w| !w.is_empty())
        .collect();
    let after = |key: &str| -> Result<&str, String> {
        words
            .iter()
            .position(|w| *w == key)
            .and_then(|i| words.get(i + 1).copied())
            .ok_or_else(|| format!("no '{key}' in tc output: {}", out.trim()))
    };
    let num = |s: &str, unit: &str| -> Result<u64, String> {
        s.strip_suffix(unit)
            .unwrap_or(s)
            .parse()
            .map_err(|e| format!("'{s}' in tc output: {e}"))
    };
    let sent_pos = words.iter().position(|w| *w == "Sent").ok_or("no 'Sent'")?;
    let backlog_pos = words
        .iter()
        .position(|w| *w == "backlog")
        .ok_or("no 'backlog'")?;
    Ok(Stats {
        sent_pkts: num(words.get(sent_pos + 3).copied().unwrap_or(""), "")?,
        dropped: num(after("dropped")?, "")?,
        backlog_bytes: num(words.get(backlog_pos + 1).copied().unwrap_or(""), "b")?,
        backlog_pkts: num(words.get(backlog_pos + 2).copied().unwrap_or(""), "p")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_epoch_in_flight() {
        let mut p = Plug::default();
        assert_eq!(p.block(), Ok(1));
        let e = p.block().unwrap_err();
        assert!(e.contains("epoch 1 is still in flight"), "{e}");
        assert!(p.release(2).unwrap_err().contains("epoch 1 is in flight"));
        assert_eq!(p.release(1), Ok(()));
        assert!(p.release(1).unwrap_err().contains("no epoch"));
        assert_eq!(p.block(), Ok(2));
        p.open();
        assert!(p.block().unwrap_err().contains("after open"));
    }

    #[test]
    fn k_epochs_in_flight_release_in_order() {
        let mut p = Plug::default();
        p.set_max(2);
        assert_eq!(p.block(), Ok(1));
        assert_eq!(p.block(), Ok(2));
        let e = p.block().unwrap_err();
        assert!(e.contains("epoch 1 is still in flight (2 at most)"), "{e}");
        assert!(p.release(2).unwrap_err().contains("epoch 1 is in flight"));
        assert_eq!(p.release(1), Ok(()));
        assert_eq!(p.block(), Ok(3));
        assert_eq!(p.in_flight(), Some(2));
    }

    #[test]
    fn argv() {
        assert_eq!(
            install_argv("up", 4096).join(" "),
            "tc qdisc add dev up root plug limit 4096"
        );
        assert_eq!(
            change_argv("up", "block").join(" "),
            "tc qdisc change dev up root plug block"
        );
    }

    #[test]
    fn parses_stats() {
        let s = "qdisc plug 81eb: root refcnt 49 \n Sent 2084 bytes 2 pkt (dropped 7, overlimits 0 requeues 0) \n backlog 3126b 3p requeues 0\n";
        assert_eq!(
            parse_stats(s).unwrap(),
            Stats {
                sent_pkts: 2,
                dropped: 7,
                backlog_bytes: 3126,
                backlog_pkts: 3
            }
        );
        assert!(parse_stats("qdisc noqueue 0: root refcnt 2\n").is_err());
        assert!(parse_stats("qdisc plug 1: root\n Sent x\n").is_err());
    }
}
