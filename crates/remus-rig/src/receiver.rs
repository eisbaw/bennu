//! PoC-A standby side (`remus-rig receive`): accepts the supervisor's
//! checkpoints over the replication link and publishes each one whole
//! (PRD invariant 3), then acknowledges it. Protocol: `checkpoint.rs`.
//!
//! Publication, per checkpoint of epoch E in the store directory:
//! stage into `ckpt-E.staging`, check its length, fsync, rename to
//! `ckpt-E`, point a fresh symlink at it and rename that over `current`,
//! fsync the directory, drop the previous checkpoint, then send `stored E`.
//! `current` is the single source of truth for what is promotable: it
//! always names a whole checkpoint, whatever point a kill hits. A staging
//! file left by a kill is never named by `current`.
//!
//! The store is a tmpfs in the rig (PRD decision 2: ACK means held in the
//! standby's memory); the fsyncs keep the code right on a real disk.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use remus_harness::text::now_ns;

use crate::checkpoint;
use crate::rig::Result;

/// Name of the symlink naming the promotable checkpoint.
pub const CURRENT: &str = "current";

/// Serve one supervisor connection on `listen`, storing into `dir`; one
/// line per stored checkpoint in `log`. Prints `listening` on stdout once
/// bound. Returns when the supervisor closes the connection.
pub fn run(listen: SocketAddr, dir: &Path, log: &Path) -> Result<()> {
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    let mut log = OpenOptions::new()
        .append(true)
        .create_new(true)
        .open(log)
        .map_err(|e| format!("{}: {e}", log.display()))?;
    writeln!(log, "remus-receiver-log 1\nclock realtime\nlisten {listen}")
        .map_err(|e| format!("receiver log: {e}"))?;
    println!("listening {listen}");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let (stream, peer) = listener.accept().map_err(|e| format!("accept: {e}"))?;
    let mut reply = stream.try_clone().map_err(|e| format!("{peer}: {e}"))?;
    let mut input = BufReader::new(stream);
    let mut last: Option<(u64, PathBuf)> = None;
    loop {
        let mut line = String::new();
        let n = input
            .read_line(&mut line)
            .map_err(|e| format!("{peer}: read header: {e}"))?;
        if n == 0 {
            writeln!(log, "{} closed {peer}", now_ns()).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let recv_t = now_ns();
        let (epoch, bytes) = checkpoint::parse_header(&line)?;
        if let Some((prev, _)) = &last
            && epoch <= *prev
        {
            return Err(format!(
                "checkpoint {epoch} after {prev}: epochs must go up"
            ));
        }
        let path = store(dir, epoch, bytes, &mut input)?;
        let stored_t = now_ns();
        if let Some((_, old)) = last.replace((epoch, path)) {
            fs::remove_file(&old).map_err(|e| format!("{}: {e}", old.display()))?;
        }
        reply
            .write_all(checkpoint::ack(epoch).as_bytes())
            .map_err(|e| format!("{peer}: ack {epoch}: {e}"))?;
        writeln!(
            log,
            "{stored_t} stored {epoch} bytes {bytes} recv-t {recv_t}"
        )
        .and_then(|()| log.flush())
        .map_err(|e| format!("receiver log: {e}"))?;
    }
}

/// Stage `bytes` from `input`, then publish them as `ckpt-<epoch>` under
/// `current`. Returns the published file.
fn store(dir: &Path, epoch: u64, bytes: u64, input: &mut impl Read) -> Result<PathBuf> {
    let name = checkpoint::stored_name(epoch);
    let staging = dir.join(format!("{name}.staging"));
    let published = dir.join(&name);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging)
        .map_err(|e| format!("{}: {e}", staging.display()))?;
    let got = io::copy(&mut input.take(bytes), &mut f)
        .map_err(|e| format!("checkpoint {epoch}: receive: {e}"))?;
    if got != bytes {
        return Err(format!(
            "checkpoint {epoch}: {got} of {bytes} bytes before the stream ended; \
             {} is not published",
            staging.display()
        ));
    }
    f.sync_all()
        .map_err(|e| format!("{}: fsync: {e}", staging.display()))?;
    fs::rename(&staging, &published).map_err(|e| format!("{}: {e}", published.display()))?;
    let link = dir.join(format!("{CURRENT}.staging"));
    symlink(&name, &link).map_err(|e| format!("{}: {e}", link.display()))?;
    fs::rename(&link, dir.join(CURRENT)).map_err(|e| format!("{}: {e}", link.display()))?;
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| format!("{}: fsync: {e}", dir.display()))?;
    Ok(published)
}

/// The promotable checkpoint in `dir`: its epoch and path, from `current`.
pub fn current(dir: &Path) -> Result<(u64, PathBuf)> {
    let link = dir.join(CURRENT);
    let target = fs::read_link(&link).map_err(|e| format!("{}: {e}", link.display()))?;
    let name = target
        .to_str()
        .ok_or_else(|| format!("{}: not UTF-8", link.display()))?;
    Ok((checkpoint::epoch_of_name(name)?, dir.join(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        // Under target/, like the integration tests' CARGO_TARGET_TMPDIR.
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/unit-tmp/receiver-{name}-{}-{}",
            std::process::id(),
            now_ns()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn publishes_whole_checkpoints_under_current() {
        let d = scratch("whole");
        store(&d, 1, 3, &mut &b"abc"[..]).unwrap();
        assert_eq!(current(&d).unwrap(), (1, d.join("ckpt-1")));
        store(&d, 2, 2, &mut &b"xyz"[..]).unwrap();
        let (e, p) = current(&d).unwrap();
        assert_eq!((e, fs::read(p).unwrap()), (2, b"xy".to_vec()));
    }

    #[test]
    fn a_short_stream_is_never_published() {
        let d = scratch("short");
        store(&d, 1, 3, &mut &b"abc"[..]).unwrap();
        let e = store(&d, 2, 10, &mut &b"abc"[..]).unwrap_err();
        assert!(e.contains("3 of 10 bytes"), "{e}");
        assert_eq!(current(&d).unwrap(), (1, d.join("ckpt-1")));
        assert!(!d.join("ckpt-2").exists());
    }
}
