//! Outside the rig: preflight checks and entering the holder.
//!
//! The holder is `unshare --user --map-root-user --net --mount --pid --fork
//! --kill-child --mount-proc`, exec'd in place of `remus-rig scenario`, so
//! the process a caller started *is* the holder. Its child is PID 1 of a
//! fresh PID namespace and runs the scenario; every rig process is a
//! descendant inside that PID namespace. Killing the holder SIGKILLs PID 1
//! (`--kill-child`), the kernel then kills the rest of the PID namespace,
//! and each network namespace is freed with its last process. Concurrent
//! runs share nothing: each has its own user, mount, PID and network
//! namespaces, so equal names and addresses never meet.

use std::fs::OpenOptions;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

use crate::rig::Result;

/// Tools the rig runs; all come from the flake's dev shell.
pub const TOOLS: [&str; 11] = [
    "unshare",
    "nsenter",
    "ip",
    "tc",
    "tcpdump",
    "sysctl",
    "ping",
    "arping",
    "kill",
    "sha256sum",
    "mount",
];

const KVM_MAJOR: u64 = 10;
const KVM_MINOR: u64 = 232;

const HOLDER_FLAGS: [&str; 8] = [
    "--user",
    "--map-root-user",
    "--net",
    "--mount",
    "--pid",
    "--fork",
    "--kill-child",
    "--mount-proc",
];

/// Everything the rig needs from the host. Each failure says what is
/// missing and how to get it; the rig never skips instead.
pub fn preflight() -> Result<()> {
    check_kvm(Path::new("/dev/kvm"))?;
    check_tools()?;
    check_userns()
}

/// `path` must be the KVM character device (10:232), readable and
/// writable. A bind-mounted stand-in (say /dev/null) is rejected.
pub fn check_kvm(path: &Path) -> Result<()> {
    let p = path.display();
    let md = std::fs::metadata(path).map_err(|e| {
        format!("{p}: {e}: KVM is required (load kvm_intel/kvm_amd; in a VM enable nested virtualisation)")
    })?;
    let (major, minor) = dev_numbers(md.rdev());
    if !md.file_type().is_char_device() || (major, minor) != (KVM_MAJOR, KVM_MINOR) {
        return Err(format!(
            "{p} is not the KVM device (expected char {KVM_MAJOR}:{KVM_MINOR}, found {}{major}:{minor})",
            if md.file_type().is_char_device() {
                "char "
            } else {
                "a non-device "
            }
        ));
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("{p}: {e}: add your user to the kvm group"))?;
    Ok(())
}

/// Linux `dev_t` encoding (glibc `major()`/`minor()`).
fn dev_numbers(rdev: u64) -> (u64, u64) {
    let major = ((rdev >> 32) & 0xffff_f000) | ((rdev >> 8) & 0x0000_0fff);
    let minor = ((rdev >> 12) & 0xffff_ff00) | (rdev & 0x0000_00ff);
    (major, minor)
}

fn check_tools() -> Result<()> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let missing: Vec<&str> = TOOLS
        .iter()
        .copied()
        .filter(|t| !std::env::split_paths(&path).any(|d| d.join(t).is_file()))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "missing tools on PATH: {}: run inside `nix develop`",
            missing.join(", ")
        ))
    }
}

/// Create (and drop) the same namespaces the holder will.
fn check_userns() -> Result<()> {
    let out = Command::new("unshare")
        .args(HOLDER_FLAGS)
        .args(["--", "true"])
        .output()
        .map_err(|e| format!("unshare: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "user namespaces unavailable: 'unshare {} -- true' failed ({}): {}. \
         Check user.max_user_namespaces and kernel.unprivileged_userns_clone; \
         on Ubuntu 23.10+ AppArmor blocks them unless \
         kernel.apparmor_restrict_unprivileged_userns=0 or a profile allows it",
        HOLDER_FLAGS.join(" "),
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// Replace this process with the holder running `remus-rig __inner args`.
/// Returns only on failure.
pub fn exec_holder(args: &[String]) -> String {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return format!("current_exe: {e}"),
    };
    let e = Command::new("unshare")
        .args(HOLDER_FLAGS)
        .arg("--")
        .arg(exe)
        .arg("__inner")
        .args(args)
        .exec();
    format!("exec unshare: {e}")
}

/// Nest user namespaces until the kernel refuses another (its depth limit
/// is 32), then exec `argv`. Lets the selftest show the rig fails loudly
/// without user namespaces, using a real kernel refusal, not a fake.
pub fn exhaust_userns_then_exec(argv: &[String]) -> String {
    let Some((prog, rest)) = argv.split_first() else {
        return "__exhaust-userns: no command".to_string();
    };
    let can_nest = Command::new("unshare")
        .args(["--user", "--map-root-user", "--", "true"])
        .output()
        .is_ok_and(|o| o.status.success());
    let e = if can_nest {
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => return format!("current_exe: {e}"),
        };
        Command::new("unshare")
            .args(["--user", "--map-root-user", "--"])
            .arg(exe)
            .arg("__exhaust-userns")
            .args(argv)
            .exec()
    } else {
        Command::new(prog).args(rest).exec()
    };
    format!("exec: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_dev_numbers() {
        // /dev/kvm on Linux: makedev(10, 232).
        assert_eq!(dev_numbers((10 << 8) | 232), (10, 232));
        // /dev/null: makedev(1, 3).
        assert_eq!(dev_numbers((1 << 8) | 3), (1, 3));
        // Large minor numbers use the high bits.
        assert_eq!(
            dev_numbers((259 << 8) | (0x12300 << 12) | 0x45),
            (259, 0x12345)
        );
    }

    #[test]
    fn rejects_non_kvm_paths() {
        let e = check_kvm(Path::new("/nonexistent/kvm")).unwrap_err();
        assert!(e.contains("KVM is required"), "{e}");
        if Path::new("/dev/null").exists() {
            let e = check_kvm(Path::new("/dev/null")).unwrap_err();
            assert!(e.contains("not the KVM device") && e.contains("1:3"), "{e}");
        }
    }
}
