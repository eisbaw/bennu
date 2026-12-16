//! Real-time scheduling for the threads a false failover hangs on: the
//! supervisor's heartbeat senders and the standby's detector (TASK-0177,
//! TASK-0110). Under host load a SCHED_OTHER heartbeat thread waits for a
//! CPU; a wait past the detector's timeout is a spurious failover.
//!
//! `BENNU_HEARTBEAT_RTPRIO=<1..=99>` (set by `bennu-node.service`) puts
//! each of those threads, and only them, in SCHED_FIFO at that priority;
//! unset, they stay as they are (the rig: an unprivileged user namespace
//! cannot raise a priority). A set value that cannot be applied ends the
//! role at start: the operator asked for it.

use std::thread::{self, JoinHandle};

type Result<T> = std::result::Result<T, String>;

/// The environment variable that asks for SCHED_FIFO.
pub const ENV: &str = "BENNU_HEARTBEAT_RTPRIO";

/// The SCHED_FIFO priority `value` asks for; `None` when unset or empty.
/// Pure.
pub fn parse(value: Option<&str>) -> Result<Option<i32>> {
    match value {
        None | Some("") => Ok(None),
        Some(v) => match v.parse::<i32>() {
            Ok(p) if (1..=99).contains(&p) => Ok(Some(p)),
            _ => Err(format!("{ENV}='{v}': not a SCHED_FIFO priority 1..99")),
        },
    }
}

/// The priority this process's environment asks for.
pub fn from_env() -> Result<Option<i32>> {
    parse(std::env::var(ENV).ok().as_deref())
}

#[repr(C)]
struct SchedParam {
    sched_priority: i32,
}

const SCHED_FIFO: i32 = 1;

unsafe extern "C" {
    fn sched_setscheduler(pid: i32, policy: i32, param: *const SchedParam) -> i32;
}

/// Put the calling thread in SCHED_FIFO at `prio`.
fn set_fifo(prio: i32) -> Result<()> {
    let p = SchedParam {
        sched_priority: prio,
    };
    // SAFETY: pid 0 is the calling thread; `p` outlives the call.
    if unsafe { sched_setscheduler(0, SCHED_FIFO, &p) } == 0 {
        Ok(())
    } else {
        Err(format!(
            "SCHED_FIFO {prio}: {}",
            std::io::Error::last_os_error()
        ))
    }
}

/// Run `f` on a new thread named `name`, in SCHED_FIFO at `prio` if
/// given. Returns once the thread runs in its class, or the error that
/// kept it from it (then `f` never runs).
pub fn spawn<F>(name: &str, prio: Option<i32>, f: F) -> Result<JoinHandle<()>>
where
    F: FnOnce() + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let h = thread::Builder::new()
        .name(name.to_string())
        .spawn(move || {
            let set = prio.map_or(Ok(()), set_fifo);
            let ok = set.is_ok();
            let _ = tx.send(set);
            if ok {
                f();
            }
        })
        .map_err(|e| format!("{name} thread: {e}"))?;
    rx.recv()
        .map_err(|e| format!("{name} thread: {e}"))?
        .map_err(|e| format!("{name} thread: {e}"))?;
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priorities_parse_and_junk_is_refused() {
        assert_eq!(parse(None), Ok(None));
        assert_eq!(parse(Some("")), Ok(None));
        assert_eq!(parse(Some("10")), Ok(Some(10)));
        assert_eq!(parse(Some("99")), Ok(Some(99)));
        for bad in ["0", "100", "-1", "fifo", " 10"] {
            let e = parse(Some(bad)).unwrap_err();
            assert!(e.contains(ENV) && e.contains(bad), "{e}");
        }
    }

    #[test]
    fn a_class_that_cannot_be_set_is_an_error_and_f_never_runs() {
        // Unprivileged, RLIMIT_RTPRIO 0 (the rig, CI): refused. Where it
        // is allowed (root), the thread runs f.
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let r = std::sync::Arc::clone(&ran);
        match spawn("rt-test", Some(1), move || {
            r.store(true, std::sync::atomic::Ordering::SeqCst)
        }) {
            Err(e) => {
                assert!(e.contains("rt-test") && e.contains("SCHED_FIFO 1"), "{e}");
                assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
            }
            Ok(h) => {
                h.join().unwrap();
                assert!(ran.load(std::sync::atomic::Ordering::SeqCst));
            }
        }
    }

    #[test]
    fn no_priority_runs_f_as_is() {
        let h = spawn("plain-test", None, || {}).unwrap();
        h.join().unwrap();
    }
}
