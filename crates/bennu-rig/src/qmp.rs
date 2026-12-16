//! A minimal QMP client: one command at a time, replies as raw JSON text.
//! The rig only needs a handful of commands (migration and status), so
//! there is no JSON library; [`field`] reads a scalar out of a reply.
//!
//! QEMU writes one message per line (no pretty printing). A command's
//! reply is the next `{"return": ...}` or `{"error": ...}` line; `event`
//! lines in between go to the transcript and, on a connection that asked
//! for them ([`Qmp::keep_events`]), are kept in order for
//! [`Qmp::wait_event`].
//!
//! The socket path: QEMU binds `qmp.sock` relative to its working
//! directory (the VM's directory), and the rig connects through
//! `/proc/self/fd/<dir fd>/qmp.sock`, so neither side is limited by the
//! 108-byte `sun_path` however deep the run directory is.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::rig::Result;

/// File name of the rig's QMP socket in a VM's directory.
pub const SOCKET: &str = "qmp.sock";
/// File name of the supervisor's QMP socket: a second monitor, so the
/// supervisor process and the rig never share one connection.
pub const SUPERVISOR_SOCKET: &str = "supervisor.sock";
/// File name of the output gate's QMP socket: the supervisor drives an
/// in-QEMU gate (`filter-bennu`) and reads its events on a connection of
/// their own.
pub const GATE_SOCKET: &str = "gate.sock";
/// File name of the liveness monitor: the supervisor's heartbeat asks
/// QEMU on it whether its main loop still answers (`detect.rs`).
pub const LIVENESS_SOCKET: &str = "liveness.sock";
/// File name of the queue sampler's monitor: the supervisor records the
/// output queue's waterlevel on it (`waterlevel.rs`).
pub const QUEUE_SOCKET: &str = "queue.sock";
/// Bounds one command's reply. Migration commands return at once (the
/// migration runs in the background), so this only catches a hung QEMU.
/// Not for `x-bennu-cut`: a seed cut of a large guest takes longer
/// ([`Qmp::execute_unbounded`]).
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// The error text when QEMU's end of a monitor went away: EOF, or a reset
/// when QEMU was killed with bytes unread (the same event, raced).
pub const CLOSED: &str = "QMP closed the connection";

/// Set once any monitor of this process read [`CLOSED`]: its QEMU ended.
static CLOSED_SEEN: AtomicBool = AtomicBool::new(false);

/// Whether a monitor of this process saw its QEMU close it. A process that
/// holds monitors of one QEMU only (the supervisor) reads it as that
/// QEMU's end.
pub fn closed_seen() -> bool {
    CLOSED_SEEN.load(Ordering::SeqCst)
}

/// What one line from QMP is.
#[derive(Debug, PartialEq, Eq)]
pub enum Line<'a> {
    Greeting,
    Event,
    /// The whole `{"return": ...}` line.
    Return(&'a str),
    /// The whole `{"error": ...}` line.
    Error(&'a str),
}

/// Classify one QMP line. Pure.
pub fn classify(line: &str) -> Result<Line<'_>> {
    let l = line.trim();
    let key = l
        .strip_prefix('{')
        .map(str::trim_start)
        .and_then(|r| r.strip_prefix('"'))
        .and_then(|r| r.split_once('"'))
        .map(|(k, _)| k)
        .ok_or_else(|| format!("QMP: not a JSON object: '{l}'"))?;
    match key {
        "QMP" => Ok(Line::Greeting),
        "return" => Ok(Line::Return(l)),
        "error" => Ok(Line::Error(l)),
        // Events start with "timestamp" or "event", depending on version.
        "event" | "timestamp" => Ok(Line::Event),
        other => Err(format!("QMP: unexpected message '{other}': '{l}'")),
    }
}

/// The scalar value of `"key":` in `json`: a number, `true`/`false`, or a
/// string without escapes (returned without quotes). The key must occur
/// exactly once, so a reply that nests the same name twice is an error
/// rather than a silent pick of the first. Pure.
pub fn field<'a>(json: &'a str, key: &str) -> Result<&'a str> {
    let pat = format!("\"{key}\":");
    let mut hits = json.match_indices(&pat);
    let (i, _) = hits
        .next()
        .ok_or_else(|| format!("QMP: no '{key}' in {json}"))?;
    if hits.next().is_some() {
        return Err(format!("QMP: '{key}' occurs more than once in {json}"));
    }
    let rest = json[i + pat.len()..].trim_start();
    if let Some(s) = rest.strip_prefix('"') {
        let end = s
            .find('"')
            .ok_or_else(|| format!("QMP: unterminated string for '{key}' in {json}"))?;
        let v = &s[..end];
        if v.contains('\\') {
            return Err(format!("QMP: escaped string for '{key}' in {json}"));
        }
        return Ok(v);
    }
    let end = rest
        .find(|c: char| c == ',' || c == '}' || c == ']' || c.is_whitespace())
        .unwrap_or(rest.len());
    let v = &rest[..end];
    if v.is_empty() || v.starts_with('{') || v.starts_with('[') {
        return Err(format!("QMP: '{key}' is not a scalar in {json}"));
    }
    Ok(v)
}

/// [`field`] as an unsigned number.
pub fn field_u64(json: &str, key: &str) -> Result<u64> {
    let v = field(json, key)?;
    v.parse()
        .map_err(|_| format!("QMP: '{key}' is '{v}', not an unsigned number"))
}

/// The text of a `human-monitor-command` reply (`{"return": "<text>"}`),
/// with the JSON escapes QEMU uses for it undone. Pure.
pub fn hmp_text(reply: &str) -> Result<String> {
    let pat = "\"return\": \"";
    let i = reply
        .find(pat)
        .ok_or_else(|| format!("QMP: no string 'return' in {reply}"))?;
    let mut out = String::new();
    let mut chars = reply[i + pat.len()..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Ok(out),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(c @ ('"' | '\\' | '/')) => out.push(c),
                other => return Err(format!("QMP: escape \\{other:?} in {reply}")),
            },
            c => out.push(c),
        }
    }
    Err(format!("QMP: unterminated 'return' string in {reply}"))
}

/// A connection to one QEMU's QMP monitor, in command mode. Every line in
/// both directions goes to the transcript file.
pub struct Qmp {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    transcript: crate::evlog::Sink,
    what: String,
    /// Bytes of a line a timed-out read left incomplete.
    partial: Vec<u8>,
    /// Events not yet taken by [`Qmp::wait_event`]; `None` unless the
    /// connection asked for them ([`Qmp::keep_events`]).
    events: Option<VecDeque<String>>,
    /// Bounds [`Qmp::execute`]'s wait for a reply ([`REPLY_TIMEOUT`]).
    reply_timeout: Duration,
    /// A reply timed out: it is late, not lost, and would be read as the
    /// next command's. The connection takes no more commands.
    out_of_step: bool,
}

impl Qmp {
    /// The connection over `s`, before QEMU's greeting is read.
    fn over(s: UnixStream, transcript: crate::evlog::Sink, what: &str) -> Result<Qmp> {
        let writer = s.try_clone().map_err(|e| format!("{what}: {e}"))?;
        Ok(Qmp {
            reader: BufReader::new(s),
            writer,
            transcript,
            what: what.to_string(),
            partial: Vec::new(),
            events: None,
            reply_timeout: REPLY_TIMEOUT,
            out_of_step: false,
        })
    }

    /// Connect to `<dir>/<socket>` ([`SOCKET`] or [`SUPERVISOR_SOCKET`]),
    /// read the greeting, enter command mode. One attempt: the caller
    /// retries while QEMU starts up.
    pub fn connect(dir: &Path, socket: &str, transcript: &Path, what: &str) -> Result<Qmp> {
        let d = File::open(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = format!("/proc/self/fd/{}/{socket}", d.as_raw_fd());
        let s = UnixStream::connect(&path)
            .map_err(|e| format!("{what}: connect {}/{socket}: {e}", dir.display()))?;
        drop(d);
        let transcript = crate::evlog::Sink::append_or_create(transcript)?;
        let mut q = Qmp::over(s, transcript, what)?;
        let greeting = q.read_line()?;
        if classify(&greeting)? != Line::Greeting {
            return Err(format!("{what}: QMP greeting expected, got '{greeting}'"));
        }
        q.execute(r#"{"execute": "qmp_capabilities"}"#)?;
        // QEMU answers now: a close seen while connecting (a retried
        // greeting) was not its end.
        CLOSED_SEEN.store(false, Ordering::SeqCst);
        Ok(q)
    }

    /// Keep the events that arrive from now on for [`Qmp::wait_event`].
    pub fn keep_events(&mut self) {
        self.events.get_or_insert_with(VecDeque::new);
    }

    fn log(&mut self, dir: &str, line: &str) {
        // The transcript is for humans; failing to write it must not hide
        // the command's result, but must not be silent either.
        if let Err(e) = writeln!(self.transcript, "{dir} {}", line.trim_end()) {
            eprintln!("bennu-rig: warning: {} QMP transcript: {e}", self.what);
        }
    }

    fn read_line(&mut self) -> Result<String> {
        self.read_reply_line(Some(self.reply_timeout))
    }

    /// The next whole line, waiting at most `timeout` (`None`: no bound).
    /// A timeout leaves the connection out of step: the line is late, not
    /// lost, and would be read as the answer to whatever is sent next.
    fn read_reply_line(&mut self, timeout: Option<Duration>) -> Result<String> {
        let l = self.read_line_within(timeout)?;
        l.ok_or_else(|| {
            self.out_of_step = true;
            format!(
                "{}: QMP read: nothing within {:?}; the connection takes no more commands",
                self.what,
                timeout.unwrap_or_default()
            )
        })
    }

    /// The next whole line, or `None` if `timeout` (`None`: no bound)
    /// passed first. A line cut by the timeout is kept and completed by
    /// the next read.
    fn read_line_within(&mut self, timeout: Option<Duration>) -> Result<Option<String>> {
        // Zero would mean "block forever" to the socket.
        let t = timeout.map(|t| t.max(Duration::from_micros(1)));
        self.reader
            .get_ref()
            .set_read_timeout(t)
            .map_err(|e| format!("{}: {e}", self.what))?;
        match self.reader.read_until(b'\n', &mut self.partial) {
            Ok(_) if self.partial.ends_with(b"\n") => {
                let l = String::from_utf8(std::mem::take(&mut self.partial))
                    .map_err(|e| format!("{}: QMP sent non-UTF-8: {e}", self.what))?;
                self.log("<-", &l);
                Ok(Some(l))
            }
            Ok(_) => {
                CLOSED_SEEN.store(true, Ordering::SeqCst);
                Err(format!("{}: {CLOSED}", self.what))
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None),
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {
                CLOSED_SEEN.store(true, Ordering::SeqCst);
                Err(format!("{}: {CLOSED} ({e})", self.what))
            }
            Err(e) => Err(format!("{}: QMP read: {e}", self.what)),
        }
    }

    /// The oldest kept event (its whole line), waiting at most `timeout`
    /// for one; `None` if none came. Only between commands, on a
    /// connection that keeps events.
    pub fn wait_event(&mut self, timeout: Duration) -> Result<Option<String>> {
        let what = self.what.clone();
        let queued = self
            .events
            .as_mut()
            .ok_or_else(|| format!("{what}: wait_event without keep_events"))?;
        if let Some(e) = queued.pop_front() {
            return Ok(Some(e));
        }
        let Some(l) = self.read_line_within(Some(timeout))? else {
            return Ok(None);
        };
        match classify(&l)? {
            Line::Event => Ok(Some(l.trim_end().to_string())),
            _ => Err(format!(
                "{what}: QMP sent '{}' with no command pending",
                l.trim_end()
            )),
        }
    }

    /// Send one command (a JSON object, one line) and return its
    /// `{"return": ...}` line; an `{"error": ...}` reply is an error. The
    /// reply is awaited at most [`REPLY_TIMEOUT`]; after a timeout the
    /// connection refuses every later command.
    pub fn execute(&mut self, cmd: &str) -> Result<String> {
        self.execute_within(cmd, Some(self.reply_timeout))
    }

    /// [`Qmp::execute`] without a bound on the wait: for commands whose
    /// time grows with the guest (a seed cut reads all of RAM) and for
    /// questions whose late answer is the point (liveness). A hung QEMU
    /// is the heartbeat's to report, not this caller's.
    pub fn execute_unbounded(&mut self, cmd: &str) -> Result<String> {
        self.execute_within(cmd, None)
    }

    fn execute_within(&mut self, cmd: &str, timeout: Option<Duration>) -> Result<String> {
        if self.out_of_step {
            return Err(format!(
                "{}: {cmd}: refused, out of step: an earlier reply timed out",
                self.what
            ));
        }
        self.log("->", cmd);
        self.writer
            .write_all(format!("{cmd}\n").as_bytes())
            .map_err(|e| format!("{}: QMP write: {e}", self.what))?;
        loop {
            let l = self.read_reply_line(timeout)?;
            match classify(&l)? {
                Line::Return(r) => return Ok(r.to_string()),
                Line::Error(e) => return Err(format!("{}: {cmd}: {e}", self.what)),
                Line::Event => {
                    if let Some(q) = self.events.as_mut() {
                        q.push_back(l.trim_end().to_string());
                    }
                }
                Line::Greeting => {}
            }
        }
    }
}

/// Tests: a connection in command mode to a fake QEMU that answers the
/// n-th command with `script[n]` (after its delay; `{"return": {}}` at
/// once past the script's end). The receiver yields each command line
/// the fake read, in order.
#[cfg(test)]
pub fn fake(
    reply_timeout: Duration,
    script: Vec<(Duration, &'static str)>,
) -> (Qmp, std::sync::mpsc::Receiver<String>) {
    let (ours, qemu) = UnixStream::pair().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut w = qemu.try_clone().unwrap();
        let mut script = script.into_iter();
        for line in BufReader::new(qemu).lines() {
            let Ok(line) = line else { return };
            let _ = tx.send(line);
            let (delay, reply) = script
                .next()
                .unwrap_or((Duration::ZERO, r#"{"return": {}}"#));
            std::thread::sleep(delay);
            if writeln!(w, "{reply}").is_err() {
                return;
            }
        }
    });
    let mut q = Qmp::over(
        ours,
        crate::evlog::Sink::from_file(File::create("/dev/null").unwrap(), Path::new("/dev/null")),
        "fake QEMU",
    )
    .unwrap();
    q.reply_timeout = reply_timeout;
    (q, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reply that comes after its command timed out must not be taken
    /// for the reply of the next command on the same connection.
    #[test]
    fn a_late_reply_is_never_the_next_commands() {
        let (mut q, _) = fake(
            Duration::from_millis(50),
            vec![
                (Duration::from_millis(300), r#"{"return": {"n": 1}}"#),
                (Duration::ZERO, r#"{"return": {"n": 2}}"#),
            ],
        );
        let e = q.execute(r#"{"execute": "one"}"#).unwrap_err();
        assert!(e.contains("nothing within"), "{e}");
        std::thread::sleep(Duration::from_millis(400));
        match q.execute(r#"{"execute": "two"}"#) {
            Ok(r) => assert_ne!(field_u64(&r, "n").unwrap(), 1, "took one's reply for two's"),
            Err(e) => assert!(e.contains("out of step"), "{e}"),
        }
    }

    /// A QEMU killed with our command unread resets the socket instead of
    /// closing it: both must read as [`CLOSED`].
    #[test]
    fn a_reset_and_an_eof_both_read_as_closed() {
        for unread in [false, true] {
            let (ours, qemu) = UnixStream::pair().unwrap();
            let mut q = Qmp::over(
                ours,
                crate::evlog::Sink::from_file(
                    File::create("/dev/null").unwrap(),
                    Path::new("/dev/null"),
                ),
                "gate QMP",
            )
            .unwrap();
            if unread {
                q.writer.write_all(b"{}\n").unwrap();
            }
            drop(qemu);
            let e = q
                .read_line_within(Some(Duration::from_secs(1)))
                .unwrap_err();
            assert!(e.contains(CLOSED), "{e}");
            assert_eq!(e.contains("reset"), unread, "{e}");
        }
    }

    #[test]
    fn hmp_text_undoes_escapes() {
        let r = r#"{"return": "  Block Name\r\n  pc.bios \"x\"\\\r\n"}"#;
        assert_eq!(
            hmp_text(r).unwrap(),
            "  Block Name\r\n  pc.bios \"x\"\\\r\n"
        );
        assert!(hmp_text(r#"{"return": {}}"#).is_err());
        assert!(hmp_text(r#"{"return": "open"#).is_err());
    }

    const MIGRATE: &str = r#"{"return": {"status": "completed", "setup-time": 3, "downtime": 21, "total-time": 512, "ram": {"total": 134807552, "remaining": 0, "transferred": 23861297, "downtime-bytes": 4096, "mbps": 373.1}}}"#;

    #[test]
    fn classifies_qmp_lines() {
        assert_eq!(
            classify(r#"{"QMP": {"version": {}}}"#).unwrap(),
            Line::Greeting
        );
        assert_eq!(
            classify(r#"{"return": {}}"#).unwrap(),
            Line::Return(r#"{"return": {}}"#)
        );
        assert!(matches!(
            classify(r#"{"error": {"class": "GenericError"}}"#).unwrap(),
            Line::Error(_)
        ));
        assert_eq!(
            classify(r#"{"timestamp": {"seconds": 1}, "event": "RESUME"}"#).unwrap(),
            Line::Event
        );
        assert!(classify("garbage").is_err());
        assert!(classify(r#"{"other": 1}"#).is_err());
    }

    #[test]
    fn reads_scalar_fields_exactly() {
        assert_eq!(field(MIGRATE, "status").unwrap(), "completed");
        assert_eq!(field_u64(MIGRATE, "downtime").unwrap(), 21);
        assert_eq!(field_u64(MIGRATE, "total-time").unwrap(), 512);
        assert_eq!(field_u64(MIGRATE, "transferred").unwrap(), 23861297);
        // "downtime" does not match "downtime-bytes": the quote is part of
        // the pattern.
        assert_eq!(field_u64(MIGRATE, "downtime-bytes").unwrap(), 4096);
        assert_eq!(field(MIGRATE, "mbps").unwrap(), "373.1");
        assert!(field_u64(MIGRATE, "mbps").is_err());
        assert!(
            field(MIGRATE, "missing")
                .unwrap_err()
                .contains("no 'missing'")
        );
        assert!(field(MIGRATE, "ram").unwrap_err().contains("not a scalar"));
    }

    #[test]
    fn a_key_that_occurs_twice_is_refused() {
        let j = r#"{"return": {"ram": {"total": 1}, "disk": {"total": 2}}}"#;
        assert!(field(j, "total").unwrap_err().contains("more than once"));
    }

    #[test]
    fn escaped_or_unterminated_strings_are_refused() {
        assert!(field(r#"{"a": "x\"y"}"#, "a").is_err());
        assert!(field(r#"{"a": "xy"#, "a").is_err());
        assert_eq!(field(r#"{"a":true}"#, "a").unwrap(), "true");
    }
}
