//! Evidence logs (TASK-0164): one policy per process.
//!
//! - complete (the default, every rig-driven run): every line is kept and a
//!   write error is the caller's error, as it always was: a judge that
//!   reads a log with a hole would judge wrong.
//! - bounded (`--logs bounded`, set by the node agent for itself and its
//!   children): a file that would grow past [`CAP`] is renamed to
//!   `<name>.1` (replacing the older one) and a new one started, and a
//!   failed open or write is reported on stderr and dropped. A full or read-only file
//!   system costs evidence, never the supervisor or the receiver: nothing
//!   decides by reading these logs.
//!
//! Rotation renames, never copies: a copy of the old file blocked for
//! seconds on a loaded ZFS host, and the supervisor writes its logs on
//! the cut path. Every write checks that the path still names this
//! handle's file; another handle of the same log (the receiver's threads)
//! that rotated it, or a file that could not be opened before, makes it
//! reopen the path. A bounded log is evidence, not a record.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::rig::Result;

/// Bytes a bounded log grows to before it is rotated; with the one older
/// copy a log takes at most twice this.
pub const CAP: u64 = 32 << 20;

static BOUNDED: AtomicBool = AtomicBool::new(false);

/// The process's policy, from `--logs complete|bounded`.
pub fn set_policy(word: &str) -> Result<()> {
    match word {
        "complete" => BOUNDED.store(false, Ordering::SeqCst),
        "bounded" => BOUNDED.store(true, Ordering::SeqCst),
        w => return Err(format!("--logs {w}: want complete or bounded")),
    }
    Ok(())
}

pub fn bounded() -> bool {
    BOUNDED.load(Ordering::SeqCst)
}

/// An evidence log file under the process's policy.
#[derive(Debug)]
pub struct Sink {
    /// None: bounded, and the file could not be opened.
    file: Option<File>,
    path: PathBuf,
    cap: u64,
    /// Bounded: the last write failed (reported once per streak).
    failing: bool,
}

impl Sink {
    /// A new file (refused if it exists, as every evidence log is).
    pub fn create_new(path: &Path) -> Result<Sink> {
        Sink::open(path, OpenOptions::new().append(true).create_new(true))
    }

    /// An existing file, appended to.
    pub fn append(path: &Path) -> Result<Sink> {
        Sink::open(path, OpenOptions::new().append(true))
    }

    /// Appended to, created if missing.
    pub fn append_or_create(path: &Path) -> Result<Sink> {
        Sink::open(path, OpenOptions::new().append(true).create(true))
    }

    /// An already open file (tests: `/dev/null`).
    pub fn from_file(file: File, path: &Path) -> Sink {
        Sink {
            file: Some(file),
            path: path.to_path_buf(),
            cap: CAP,
            failing: false,
        }
    }

    fn open(path: &Path, o: &OpenOptions) -> Result<Sink> {
        match o.open(path) {
            Ok(f) => Ok(Sink::from_file(f, path)),
            Err(e) if bounded() => {
                eprintln!(
                    "bennu-rig: warning: {}: {e}; its lines are dropped",
                    path.display()
                );
                Ok(Sink {
                    file: None,
                    path: path.to_path_buf(),
                    cap: CAP,
                    failing: true,
                })
            }
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// A second handle of the same file (for another thread).
    pub fn try_clone(&self) -> Result<Sink> {
        let file = match &self.file {
            Some(f) => Some(
                f.try_clone()
                    .map_err(|e| format!("{}: {e}", self.path.display()))?,
            ),
            None => None,
        };
        Ok(Sink {
            file,
            path: self.path.clone(),
            cap: self.cap,
            failing: self.failing,
        })
    }

    #[cfg(test)]
    fn with_cap(mut self, cap: u64) -> Sink {
        self.cap = cap;
        self
    }

    /// Bounded: rotate if `len` more bytes would pass the cap, then write
    /// them all; any error is reported once per streak and dropped.
    fn write_bounded(&mut self, buf: &[u8]) {
        let r = self
            .current(buf.len() as u64)
            .and_then(|f| f.write_all(buf));
        match r {
            Ok(()) if self.failing => {
                self.failing = false;
                eprintln!("bennu-rig: {}: writable again", self.path.display());
            }
            Ok(()) => {}
            Err(e) if !self.failing => {
                self.failing = true;
                eprintln!(
                    "bennu-rig: warning: {}: write failed: {e}; lines dropped",
                    self.path.display()
                );
            }
            Err(_) => {}
        }
    }
}

impl Sink {
    /// Bounded: the file `more` bytes go to. The path is followed: reopened
    /// if it names another file (rotated by another handle) or none was
    /// open; renamed to [`rotated`] and started again if `more` would pass
    /// the cap.
    fn current(&mut self, more: u64) -> io::Result<&mut File> {
        use std::os::unix::fs::MetadataExt;
        let at_path = fs::metadata(&self.path).ok().map(|m| (m.dev(), m.ino()));
        let ours = match &self.file {
            Some(f) => Some(f.metadata()?),
            None => None,
        };
        match ours {
            Some(m) if Some((m.dev(), m.ino())) == at_path => {
                if m.len() > 0 && m.len() + more > self.cap {
                    fs::rename(&self.path, rotated(&self.path))?;
                    self.file = Some(
                        OpenOptions::new()
                            .append(true)
                            .create(true)
                            .open(&self.path)?,
                    );
                }
            }
            _ => {
                self.file = Some(
                    OpenOptions::new()
                        .append(true)
                        .create(true)
                        .open(&self.path)?,
                )
            }
        }
        Ok(self.file.as_mut().expect("opened above"))
    }
}

/// Where a bounded log's older copy goes. Pure.
pub fn rotated(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".1");
    PathBuf::from(p)
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if bounded() {
            self.write_bounded(buf);
            return Ok(buf.len());
        }
        match self.file.as_mut() {
            Some(f) => f.write(buf),
            None => Err(io::Error::other(format!(
                "{}: not open",
                self.path.display()
            ))),
        }
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        // One write per line where it fits: lines of two handles do not
        // interleave (the receiver's threads).
        if bounded() {
            self.write_bounded(buf);
            return Ok(());
        }
        match self.file.as_mut() {
            Some(f) => f.write_all(buf),
            None => Err(io::Error::other(format!(
                "{}: not open",
                self.path.display()
            ))),
        }
    }

    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> io::Result<()> {
        // Formatted whole, then one write: a `writeln!` line is never
        // split by another handle's line or a rotation.
        self.write_all(std::fmt::format(args).as_bytes())
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(f) if !bounded() => f.flush(),
            _ => Ok(()),
        }
    }
}

/// Write `text` to `path` whole (staged, renamed): status files. Bounded,
/// a failure is reported and dropped (the old status stays).
pub fn write_status(path: &Path, text: &str) -> Result<()> {
    let staging = path.with_extension("staging");
    match fs::write(&staging, text).and_then(|()| fs::rename(&staging, path)) {
        Ok(()) => Ok(()),
        Err(e) if bounded() => {
            eprintln!(
                "bennu-rig: warning: {}: {e}; status not updated",
                path.display()
            );
            Ok(())
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The policy is process-wide: one test sets it, the rest read files
    /// it does not touch.
    #[test]
    fn bounded_logs_rotate_and_swallow_errors_complete_ones_report() {
        let d = std::env::temp_dir().join(format!("bennu-evlog-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("x.log");
        let _ = fs::remove_file(&p);
        let _ = fs::remove_file(rotated(&p));

        // Complete: an unopenable file is an error, as is a write to /dev/full.
        set_policy("complete").unwrap();
        assert!(Sink::append(&d.join("missing.log")).is_err());
        let mut full = Sink::append(Path::new("/dev/full")).unwrap();
        assert!(full.write_all(b"line\n").is_err());

        set_policy("bounded").unwrap();
        // Bounded: the same are dropped.
        assert!(
            Sink::append(&d.join("missing.log"))
                .unwrap()
                .write_all(b"x\n")
                .is_ok()
        );
        let mut full = Sink::append(Path::new("/dev/full")).unwrap();
        assert!(full.write_all(b"line\n").is_ok());
        // A long run stays under the cap, the older copy beside it.
        let mut s = Sink::create_new(&p).unwrap().with_cap(1000);
        let mut other = s.try_clone().unwrap();
        for i in 0..300 {
            writeln!(s, "line {i:04} of a long run").unwrap();
            if i % 7 == 0 {
                other.write_all(b"from another handle\n").unwrap();
            }
        }
        let now = fs::read_to_string(&p).unwrap();
        let older = fs::read_to_string(rotated(&p)).unwrap();
        assert!(
            now.len() <= 1000 && older.len() <= 1000,
            "{} {}",
            now.len(),
            older.len()
        );
        assert!(now.ends_with("line 0299 of a long run\n"), "{now}");
        assert!(
            now.lines()
                .chain(older.lines())
                .all(|l| l.starts_with("line ") || l == "from another handle")
        );
        set_policy("complete").unwrap();
        fs::remove_dir_all(&d).unwrap();
    }
}
