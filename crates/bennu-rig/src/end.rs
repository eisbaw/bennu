//! How a role process (the supervisor, the receiver) ends, when the
//! reason decides what runs next. Decided where it happens, carried as a
//! value, and mapped to an exit code once, in `main.rs`; the node agent
//! reads only the exit code.

use std::fmt;

/// Why a role ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// A standby behind released output (PRD decision 15): start a fresh
    /// one and seed it.
    Resync(String),
    /// A primary another node holds the lease from: come back as standby.
    LostLease(String),
    /// The primary's QEMU closed its monitor: the primary ended (the rig
    /// or the host killed it), not an error of the supervisor.
    PrimaryGone(String),
    /// A self-check failed (the stall watchdog): the protection cannot be
    /// trusted. Serving under a witness the supervisor degrades instead
    /// (unprotected, reported); without one it ends, holding.
    SelfCheck(String),
    /// Anything else: an error.
    Fatal(String),
}

impl End {
    /// The text, whatever the kind.
    pub fn why(&self) -> &str {
        match self {
            End::Resync(w)
            | End::LostLease(w)
            | End::PrimaryGone(w)
            | End::SelfCheck(w)
            | End::Fatal(w) => w,
        }
    }

    /// The kind's word, for logs.
    pub fn word(&self) -> &'static str {
        match self {
            End::Resync(_) => "resync-needed",
            End::LostLease(_) => "lost-lease",
            End::PrimaryGone(_) => "primary-gone",
            End::SelfCheck(_) => "self-check",
            End::Fatal(_) => "error",
        }
    }
}

impl From<String> for End {
    fn from(e: String) -> End {
        End::Fatal(e)
    }
}

impl From<&str> for End {
    fn from(e: &str) -> End {
        End::Fatal(e.to_string())
    }
}

impl fmt::Display for End {
    /// `<word>: <why>`, so a log still names the kind.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.word(), self.why())
    }
}
