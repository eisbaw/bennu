//! TASK-0137 AC 2: a node config naming a setting the shipping path
//! refuses ends the node at start, naming the setting, before it asks the
//! witness or starts anything (no witness or QEMU exists here). And the
//! control: a config the supervisor accepts gets past that check (it then
//! waits for the unreachable witness, so it is stopped by the test).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BIN: &str = env!("CARGO_BIN_EXE_bennu-rig");

fn fresh_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("node-config-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A complete config in `dir` with `extra` lines; the witness address is a
/// closed port on loopback.
fn config(dir: &Path, extra: &str) -> PathBuf {
    let d = dir.display();
    let text = format!(
        "name primary\nrole primary\ndir {d}\nvm-dir {d}/vm\nram-file {d}/guest.ram\n\
         ram-bytes 134217728\nstore {d}\nstatus {d}/status\nlisten 127.0.0.1:1\n\
         peer 127.0.0.1:2\nheartbeat 127.0.0.1:3\npeer-heartbeat 127.0.0.1:4\n\
         witness 127.0.0.1:5\nuplink lo\nqemu-arg /nonexistent/qemu\n{extra}"
    );
    let p = dir.join("node.conf");
    std::fs::write(&p, text).unwrap();
    p
}

fn node(cfg: &Path) -> std::process::Child {
    Command::new(BIN)
        .args(["node", "--config"])
        .arg(cfg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// The node's stderr once it ended within `bound`, or `None` if it runs.
fn ended(mut c: std::process::Child, bound: Duration) -> Option<(i32, String)> {
    let deadline = Instant::now() + bound;
    while Instant::now() < deadline {
        if c.try_wait().unwrap().is_some() {
            let out = c.wait_with_output().unwrap();
            return Some((
                out.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    c.kill().unwrap();
    c.wait().unwrap();
    None
}

#[test]
fn preship_with_xlz4_pages_is_refused_at_start_naming_it() {
    let dir = fresh_dir("preship-xlz4");
    let c = node(&config(&dir, "supervise --pages xlz4 --preship 5,1\n"));
    let (code, err) = ended(c, Duration::from_secs(10)).expect("the node ends at start");
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("the supervisor refuses this config") && err.contains("--preship R,K"),
        "{err}"
    );
    assert!(err.contains("raw pages"), "{err}");
    let log = std::fs::read_to_string(dir.join("node-primary.log")).unwrap();
    assert!(
        !log.contains(" lease"),
        "asked the witness before refusing:\n{log}"
    );
}

#[test]
fn two_batches_in_flight_with_preship_is_refused_at_start_naming_it() {
    let dir = fresh_dir("inflight-preship");
    let c = node(&config(&dir, "supervise --inflight 2 --preship 5,1\n"));
    let (code, err) = ended(c, Duration::from_secs(10)).expect("the node ends at start");
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("--preship R,K") && err.contains("--inflight 1"),
        "{err}"
    );
}

#[test]
fn an_unknown_config_key_is_refused_naming_its_line() {
    let dir = fresh_dir("unknown-key");
    let c = node(&config(&dir, "inflight 2\n"));
    let (code, err) = ended(c, Duration::from_secs(10)).expect("the node ends at start");
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("unknown key") && err.contains("'inflight 2'"),
        "{err}"
    );
}

#[test]
fn an_accepted_config_gets_past_the_check_to_the_witness() {
    let dir = fresh_dir("accepted");
    let c = node(&config(&dir, "supervise --pages xlz4 --live-seed 2\n"));
    // Control: nothing refuses it, so it waits for the (absent) witness.
    assert_eq!(ended(c, Duration::from_secs(3)), None);
    let log = std::fs::read_to_string(dir.join("node-primary.log")).unwrap();
    assert!(log.contains(" lease-unreachable "), "{log}");
}
