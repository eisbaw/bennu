//! The client uplink's carrier (TASK-0132, PRD open decision 8). A
//! primary cut from its clients while its replication and witness links
//! live is an outage nobody detects: heartbeats, acks and the probe all
//! flow. So the supervisor watches its uplink and, once the carrier has
//! been down for [`UPLINK_DOWN`], steps down ([`watch`]): its heartbeats to
//! the standby and the witness say so ([`crate::detect::UPLINK_GONE`],
//! TASK-0183), which both take as a gone QEMU, at once, and the ordinary
//! claim, fence and promotion follow. The
//! standby's claim carries its own uplink's carrier, and the witness
//! grants another node's claim only with it up (`witness.rs`): a standby
//! that cannot reach the clients either is no better a primary.
//!
//! The carrier is read with `SIOCGIFFLAGS` in this process's network
//! namespace: up means `IFF_UP` and `IFF_RUNNING` (the kernel clears
//! `IFF_RUNNING` when the link's operational state is not up, which a lost
//! carrier causes). Only a dead link is seen: a live link to a dead
//! switch further on is not (no gateway ping, by decision).

use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use bennu_harness::text::now_ns;

use crate::rig::Result;
pub use crate::timers::UPLINK_DOWN;

const SIOCGIFFLAGS: u64 = 0x8913;
const IFF_UP: u16 = 0x1;
const IFF_RUNNING: u16 = 0x40;
const IFNAMSIZ: usize = 16;

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

/// Whether `flags` (`SIOCGIFFLAGS`) say the link can carry traffic. Pure.
pub fn up(flags: u16) -> bool {
    flags & (IFF_UP | IFF_RUNNING) == IFF_UP | IFF_RUNNING
}

/// The carrier of `ifname` in this network namespace.
pub fn carrier(ifname: &str) -> Result<bool> {
    let name = ifname.as_bytes();
    if name.is_empty() || name.len() >= IFNAMSIZ || name.contains(&0) {
        return Err(format!("uplink '{ifname}': not an interface name"));
    }
    let sock = std::net::UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("uplink {ifname}: socket: {e}"))?;
    // struct ifreq: the name, then a union whose first member here is
    // short ifr_flags; 40 bytes on 64-bit Linux.
    let mut ifr = [0u8; 40];
    ifr[..name.len()].copy_from_slice(name);
    // SAFETY: `ifr` is a valid, writable struct ifreq for SIOCGIFFLAGS.
    let r = unsafe { ioctl(sock.as_raw_fd(), SIOCGIFFLAGS, ifr.as_mut_ptr()) };
    if r < 0 {
        return Err(format!(
            "uplink {ifname}: SIOCGIFFLAGS: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(up(u16::from_ne_bytes([ifr[IFNAMSIZ], ifr[IFNAMSIZ + 1]])))
}

/// The step-down rule: down once the carrier has been seen down,
/// without a sample up in between, for `bound`. Pure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepDown {
    /// When the carrier was first seen down (ns), while it stays down.
    pub down_since: Option<u64>,
}

impl StepDown {
    /// Take a sample of the carrier at `now`; returns whether to step
    /// down (stay silent).
    pub fn observe(&mut self, carrier: bool, now: u64, bound: Duration) -> bool {
        if carrier {
            self.down_since = None;
            return false;
        }
        let since = *self.down_since.get_or_insert(now);
        u128::from(now.saturating_sub(since)) >= bound.as_nanos()
    }
}

/// Watch `ifname` every `period` from a thread of its own; the flag it
/// returns is set while the supervisor steps down ([`StepDown`] with
/// [`UPLINK_DOWN`]). Changes are said on stderr. `fake_down` (the
/// `false-uplink-down` plant, armed) reads the carrier as down. A carrier
/// that cannot be read counts as down: an uplink the supervisor cannot
/// see is no reason to keep the authority.
pub fn watch(
    ifname: &str,
    period: Duration,
    fake_down: Option<Arc<AtomicBool>>,
) -> Result<Arc<AtomicBool>> {
    carrier(ifname)?;
    let silent = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&silent);
    let ifname = ifname.to_string();
    thread::Builder::new()
        .name("uplink".into())
        .spawn(move || {
            let mut rule = StepDown::default();
            let mut was = (true, false);
            loop {
                let faked = fake_down.as_ref().is_some_and(|f| f.load(Ordering::SeqCst));
                let c = !faked
                    && carrier(&ifname).unwrap_or_else(|e| {
                        eprintln!("bennu-rig supervise: {e}");
                        false
                    });
                let now = now_ns();
                let down = rule.observe(c, now, UPLINK_DOWN);
                flag.store(down, Ordering::SeqCst);
                if (c, down) != was {
                    let what = match (c, down) {
                        (true, _) => "carrier up, heartbeats on".to_string(),
                        (false, false) => "carrier down".to_string(),
                        (false, true) => format!(
                            "down {} ms: stepping down, heartbeats say so",
                            UPLINK_DOWN.as_millis()
                        ),
                    };
                    let plant = if crate::PLANTS && faked {
                        " planted-false-uplink-down"
                    } else {
                        ""
                    };
                    eprintln!("bennu-rig supervise: {now} uplink {ifname} {what}{plant}");
                    was = (c, down);
                }
                thread::sleep(period);
            }
        })
        .map_err(|e| format!("uplink thread: {e}"))?;
    Ok(silent)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn steps_down_only_after_the_bound_of_unbroken_loss() {
        let b = Duration::from_millis(50);
        let mut r = StepDown::default();
        assert!(!r.observe(true, 0, b));
        assert!(!r.observe(false, 10 * MS, b));
        assert!(!r.observe(false, 59 * MS, b));
        assert!(r.observe(false, 60 * MS, b));
        assert!(r.observe(false, 900 * MS, b));
        // One sample up ends it, and the loss counts afresh.
        assert!(!r.observe(true, 910 * MS, b));
        assert!(!r.observe(false, 920 * MS, b));
        assert!(!r.observe(false, 969 * MS, b));
        assert!(r.observe(false, 970 * MS, b));
    }

    #[test]
    fn up_needs_admin_up_and_running() {
        assert!(up(IFF_UP | IFF_RUNNING | 0x1000));
        assert!(!up(IFF_UP));
        assert!(!up(IFF_RUNNING));
        assert!(!up(0));
    }

    #[test]
    fn the_loopback_reads_up_and_a_missing_interface_is_an_error() {
        assert_eq!(carrier("lo"), Ok(true));
        assert!(carrier("no-such-if0").is_err());
        assert!(carrier("much-too-long-name").is_err());
    }
}
