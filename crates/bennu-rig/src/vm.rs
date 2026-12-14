//! IO around QEMU: which binary and guest image a run uses, their identity
//! for the run artifacts, and the KVM smoke check. The command line itself
//! comes from `qemu.rs`.
//!
//! `QEMU_BIN` and `BENNU_GUEST` come from the environment (the Justfile sets
//! both); there are no defaults here, so a run never picks up a binary the
//! caller did not name.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::qemu;
use crate::rig::Result;

/// `$QEMU_BIN`: set, non-empty, an executable file.
pub fn qemu_bin() -> Result<PathBuf> {
    let v = std::env::var_os("QEMU_BIN").unwrap_or_default();
    if v.is_empty() {
        return Err("QEMU_BIN is not set or empty: run through the Justfile \
                    (`just qemu-build` builds the default)"
            .into());
    }
    let p = PathBuf::from(v);
    let md = fs::metadata(&p).map_err(|e| format!("QEMU_BIN={}: {e}", p.display()))?;
    if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
        return Err(format!("QEMU_BIN={}: not an executable file", p.display()));
    }
    Ok(p)
}

/// The guest image directory (`$BENNU_GUEST`, `nix build .#guest`).
pub struct Guest {
    pub dir: PathBuf,
    pub kernel: PathBuf,
    pub initrd: PathBuf,
    /// Kernel release and content hashes, written by nix/guest.nix.
    pub info: String,
}

pub fn guest() -> Result<Guest> {
    let v = std::env::var_os("BENNU_GUEST").unwrap_or_default();
    if v.is_empty() {
        return Err("BENNU_GUEST is not set or empty: run through the Justfile \
                    (`just guest` builds it)"
            .into());
    }
    // Resolved, so the artifacts name the store path, not a result symlink.
    let dir = fs::canonicalize(&v)
        .map_err(|e| format!("BENNU_GUEST={}: {e}", PathBuf::from(&v).display()))?;
    let file = |name: &str| -> Result<PathBuf> {
        let p = dir.join(name);
        fs::canonicalize(&p).map_err(|e| format!("guest image {}: {e}", p.display()))
    };
    let info_path = file("guest-info")?;
    Ok(Guest {
        kernel: file("bzImage")?,
        initrd: file("initrd")?,
        info: fs::read_to_string(&info_path)
            .map_err(|e| format!("{}: {e}", info_path.display()))?,
        dir,
    })
}

impl Guest {
    pub fn image(&self) -> qemu::GuestImage<'_> {
        qemu::GuestImage {
            kernel: &self.kernel,
            initrd: &self.initrd,
        }
    }

    /// The `guest` artifact: path plus guest-info, after checking that the
    /// files about to boot have the hashes guest-info claims.
    pub fn identity(&self) -> Result<String> {
        for (key, file) in [
            ("bzImage-sha256", &self.kernel),
            ("initrd-sha256", &self.initrd),
        ] {
            let claimed = info_value(&self.info, key)
                .ok_or_else(|| format!("{}/guest-info: no {key}", self.dir.display()))?;
            let actual = sha256(file)?;
            if actual != claimed {
                return Err(format!(
                    "{}: sha256 {actual}, guest-info says {claimed}",
                    file.display()
                ));
            }
        }
        Ok(format!("path {}\n{}", self.dir.display(), self.info))
    }
}

/// Value of `key` in guest-info (`<key> <value>` lines).
fn info_value<'a>(info: &'a str, key: &str) -> Option<&'a str> {
    info.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(' '))
}

fn sha256(file: &Path) -> Result<String> {
    let out = Command::new("sha256sum")
        .arg(file)
        .output()
        .map_err(|e| format!("sha256sum {}: {e}", file.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    match text.split_whitespace().next() {
        Some(h) if out.status.success() && h.len() == 64 => Ok(h.to_string()),
        _ => Err(format!(
            "sha256sum {} failed ({}): {}",
            file.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )),
    }
}

/// The `qemu` artifact: the binary's resolved path, `--version` and hash (not
/// the source tree's description: the binary in use is what ran).
pub fn qemu_identity(bin: &Path) -> Result<String> {
    let resolved = fs::canonicalize(bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let out = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| format!("{} --version: {e}", bin.display()))?;
    let version = String::from_utf8_lossy(&out.stdout);
    let first = version.lines().next().unwrap_or("").trim();
    if !out.status.success() || first.is_empty() {
        return Err(format!(
            "{} --version failed ({}): {}{}",
            bin.display(),
            out.status,
            version,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    // The hash tells apart dev builds of one submodule commit with
    // different uncommitted patches, which --version does not.
    Ok(format!(
        "path {}\nversion {first}\nsha256 {}\n",
        resolved.display(),
        sha256(&resolved)?
    ))
}

/// QMP replies the smoke check expects, in order, for the commands it sends.
const SMOKE: [(&str, &str); 4] = [
    (r#"{"execute": "qmp_capabilities"}"#, r#"{"return": {}}"#),
    (
        r#"{"execute": "query-kvm"}"#,
        r#"{"return": {"enabled": true, "present": true}}"#,
    ),
    // -nodefaults: no implicit floppy or CD-ROM, so nothing block-shaped.
    (r#"{"execute": "query-block"}"#, r#"{"return": []}"#),
    (r#"{"execute": "quit"}"#, r#"{"return": {}}"#),
];
const SMOKE_TIMEOUT: Duration = Duration::from_secs(20);

/// Pure: check the smoke run's QMP output against [`SMOKE`].
pub fn check_smoke_output(stdout: &str) -> Result<()> {
    let replies: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(r#"{"return""#) || l.starts_with(r#"{"error""#))
        .collect();
    let want: Vec<&str> = SMOKE.iter().map(|(_, r)| *r).collect();
    if replies != want {
        return Err(format!(
            "QMP replies differ:\n  want {want:?}\n  got  {replies:?}\nfull output:\n{stdout}"
        ));
    }
    Ok(())
}

/// Start the pinned machine (`qemu::machine_args`, paused, no guest) under
/// KVM, ask QMP whether KVM is enabled and that there are no block devices,
/// quit. A QEMU that builds but cannot start the pinned machine fails here.
pub fn smoke(bin: &Path) -> Result<String> {
    let mut argv = qemu::machine_args(&qemu::Machine::default());
    argv.extend(["-S", "-qmp", "stdio"].map(String::from));
    let mut child = Command::new(bin)
        .args(&argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let input: String = SMOKE.iter().map(|(c, _)| format!("{c}\n")).collect();
    // QEMU reads QMP lines one at a time; it quits on the last one.
    child
        .stdin
        .take()
        .expect("piped")
        .write_all(input.as_bytes())
        .map_err(|e| format!("QMP write: {e}"))?;
    let deadline = Instant::now() + SMOKE_TIMEOUT;
    let status = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("QEMU did not quit within {SMOKE_TIMEOUT:?}"));
        }
        thread::sleep(Duration::from_millis(10));
    };
    let mut out = String::new();
    let mut err = String::new();
    child
        .stdout
        .take()
        .expect("piped")
        .read_to_string(&mut out)
        .map_err(|e| format!("QEMU stdout: {e}"))?;
    child
        .stderr
        .take()
        .expect("piped")
        .read_to_string(&mut err)
        .map_err(|e| format!("QEMU stderr: {e}"))?;
    let cmdline = qemu::render(
        &std::iter::once(bin.to_string_lossy().into_owned())
            .chain(argv)
            .collect::<Vec<_>>(),
    );
    if !status.success() {
        return Err(format!("{cmdline}exited {status}: {err}{out}"));
    }
    check_smoke_output(&out).map_err(|e| format!("{cmdline}{e}\nstderr: {err}"))?;
    Ok(cmdline)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"QMP": {"version": {"qemu": {"micro": 4, "minor": 1, "major": 11}}, "capabilities": ["oob"]}}
{"return": {}}
{"return": {"enabled": true, "present": true}}
{"return": []}
{"return": {}}
{"timestamp": {"seconds": 1, "microseconds": 2}, "event": "SHUTDOWN", "data": {"guest": false, "reason": "host-qmp-quit"}}
"#;

    #[test]
    fn reads_guest_info_values() {
        let info = "kernel-release 6.18.67\nbzImage-sha256 ab\ninitrd-sha256 cd\n";
        assert_eq!(info_value(info, "bzImage-sha256"), Some("ab"));
        assert_eq!(info_value(info, "initrd-sha256"), Some("cd"));
        assert_eq!(info_value(info, "bzImage"), None);
    }

    #[test]
    fn smoke_output_accepts_kvm_and_no_block_devices() {
        check_smoke_output(GOOD).unwrap();
    }

    #[test]
    fn smoke_output_rejects_tcg_block_devices_and_errors() {
        let tcg = GOOD.replace(r#""enabled": true"#, r#""enabled": false"#);
        assert!(check_smoke_output(&tcg).is_err());
        let blk = GOOD.replace(
            r#"{"return": []}"#,
            r#"{"return": [{"device": "ide2-cd0"}]}"#,
        );
        assert!(check_smoke_output(&blk).is_err());
        let err = GOOD.replace(
            r#"{"return": []}"#,
            r#"{"error": {"class": "GenericError", "desc": "x"}}"#,
        );
        assert!(
            check_smoke_output(&err)
                .unwrap_err()
                .contains("GenericError")
        );
        assert!(check_smoke_output("").is_err());
    }
}
