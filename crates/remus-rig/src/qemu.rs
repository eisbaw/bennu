//! The one place the QEMU command line is generated (PRD decision 3). Pure:
//! `vm.rs` runs what this returns and records it in the run artifacts.
//!
//! Pinned: versioned machine type, versioned CPU model with `enforce`, KVM
//! only (no TCG fallback), `-nodefaults -no-user-config` and an explicit
//! device list: one virtio-net NIC on a tap, one serial port to a file. No
//! block devices: the guest is RAM only (PRD non-goals), and its kernel has
//! no block layer. The q35 machine itself always has an ICH9 AHCI
//! controller; no drive is ever attached to it.

use std::net::Ipv4Addr;
use std::path::Path;

pub const MACHINE: &str = "pc-q35-11.1";
pub const CPU: &str = "IvyBridge-v2,enforce";
/// Guest RAM. Checkpoint cost scales with it (PRD decision 3: 128-256 MiB).
pub const RAM_MIB: u32 = 128;
/// Interface name of a VM's tap device in its node namespace; the same
/// node-bridge port name the stand-in guest uses.
pub const TAP: &str = crate::topology::GUEST_PORT;

/// The guest image: kernel and initramfs (`nix build .#guest`).
#[derive(Debug, Clone)]
pub struct GuestImage<'a> {
    pub kernel: &'a Path,
    pub initrd: &'a Path,
}

/// One VM: the guest's identity on the network and where its console goes.
#[derive(Debug, Clone)]
pub struct Vm<'a> {
    pub ip: Ipv4Addr,
    pub prefix: u8,
    pub port: u16,
    pub mac: [u8; 6],
    /// File the serial console is written to.
    pub console: &'a Path,
    /// Planted bug in the guest server (`remus_forget_seq`), for negative
    /// controls only.
    pub forget_seq: Option<u64>,
}

fn strings(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// Machine, CPU, accelerator, memory and no default devices: every QEMU
/// the rig starts begins with these, the KVM smoke check included.
pub fn machine_args() -> Vec<String> {
    let mem = format!("{RAM_MIB}M");
    strings(&[
        "-machine",
        MACHINE,
        "-cpu",
        CPU,
        "-accel",
        "kvm",
        "-smp",
        "1",
        "-m",
        &mem,
        "-nodefaults",
        "-no-user-config",
        "-display",
        "none",
        // A guest panic (e.g. init exiting) ends QEMU instead of rebooting.
        "-no-reboot",
    ])
}

/// Boot parameters; `remus_*` reach the guest's init as environment
/// variables (crates/remus-guest). They take effect only on a fresh boot:
/// a migration target runs the source's RAM, so a planted bug must be
/// planted on the VM that boots.
pub fn kernel_cmdline(vm: &Vm) -> String {
    let mut s = format!(
        "console=ttyS0 quiet panic=-1 remus_ip={}/{} remus_port={}",
        vm.ip, vm.prefix, vm.port
    );
    if let Some(seq) = vm.forget_seq {
        s.push_str(&format!(" remus_forget_seq={seq}"));
    }
    s
}

/// A path as a QEMU option value: a comma would end the value, and the
/// rig never needs one.
fn opt_path(p: &Path) -> Result<String, String> {
    let s = p
        .to_str()
        .ok_or_else(|| format!("{}: not UTF-8", p.display()))?;
    if s.contains(',') {
        return Err(format!("{s}: QEMU option paths must not contain ','"));
    }
    Ok(s.to_string())
}

/// The full argument list (without the binary) of a guest VM.
pub fn guest_args(image: &GuestImage, vm: &Vm) -> Result<Vec<String>, String> {
    let mac = crate::topology::fmt_mac(vm.mac);
    let mut a = machine_args();
    a.extend(strings(&[
        "-kernel",
        &opt_path(image.kernel)?,
        "-initrd",
        &opt_path(image.initrd)?,
        "-append",
        &kernel_cmdline(vm),
        "-netdev",
        &format!("tap,id=net0,ifname={TAP},script=no,downscript=no"),
        // romfile= : direct kernel boot, so no PXE option ROM.
        "-device",
        &format!("virtio-net-pci,netdev=net0,mac={mac},romfile="),
        "-chardev",
        &format!("file,id=console,path={}", opt_path(vm.console)?),
        "-serial",
        "chardev:console",
    ]));
    Ok(a)
}

/// Options and device models that give a guest a block device.
const BLOCK_OPTIONS: [&str; 12] = [
    "-drive",
    "-blockdev",
    "-hda",
    "-hdb",
    "-hdc",
    "-hdd",
    "-cdrom",
    "-fda",
    "-fdb",
    "-sd",
    "-mtdblock",
    "-pflash",
];
const BLOCK_DEVICES: [&str; 8] = [
    "virtio-blk",
    "scsi-",
    "ide-",
    "nvme",
    "usb-storage",
    "floppy",
    "sd-card",
    "virtio-scsi",
];

/// The first argument that would give the guest a block device, if any.
pub fn block_device(args: &[String]) -> Option<String> {
    let mut prev = "";
    for a in args {
        let device = prev == "-device" && BLOCK_DEVICES.iter().any(|d| a.starts_with(d));
        if BLOCK_OPTIONS.contains(&a.as_str()) || device {
            return Some(a.clone());
        }
        prev = a;
    }
    None
}

/// `argv` as one shell-quoted line, for the run artifacts and replay.
pub fn render(argv: &[String]) -> String {
    let quote = |s: &String| {
        let plain = !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_./=:,@+%".contains(&b));
        if plain {
            s.clone()
        } else {
            format!("'{}'", s.replace('\'', r"'\''"))
        }
    };
    let mut line = argv.iter().map(quote).collect::<Vec<_>>().join(" ");
    line.push('\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(console: &Path) -> Vm<'_> {
        Vm {
            ip: Ipv4Addr::new(10, 0, 0, 100),
            prefix: 24,
            port: 7000,
            mac: [0x52, 0x54, 0, 0, 0, 0x64],
            console,
            forget_seq: None,
        }
    }

    fn args() -> Vec<String> {
        let image = GuestImage {
            kernel: Path::new("/g/bzImage"),
            initrd: Path::new("/g/initrd"),
        };
        guest_args(&image, &vm(Path::new("/o/console.log"))).unwrap()
    }

    fn value_of(args: &[String], opt: &str) -> String {
        let i = args.iter().position(|a| a == opt).expect(opt);
        args[i + 1].clone()
    }

    #[test]
    fn guest_line_is_pinned_and_has_no_block_device() {
        let a = args();
        assert_eq!(block_device(&a), None);
        assert_eq!(value_of(&a, "-machine"), "pc-q35-11.1");
        assert_eq!(value_of(&a, "-cpu"), "IvyBridge-v2,enforce");
        assert_eq!(value_of(&a, "-accel"), "kvm");
        assert_eq!(value_of(&a, "-m"), "128M");
        for flag in ["-nodefaults", "-no-user-config", "-no-reboot"] {
            assert!(a.iter().any(|x| x == flag), "{flag}");
        }
        assert_eq!(
            value_of(&a, "-append"),
            "console=ttyS0 quiet panic=-1 remus_ip=10.0.0.100/24 remus_port=7000"
        );
        assert_eq!(
            value_of(&a, "-device"),
            "virtio-net-pci,netdev=net0,mac=52:54:00:00:00:64,romfile="
        );
        // Exactly one device and one NIC backend: nothing implicit.
        assert_eq!(a.iter().filter(|x| *x == "-device").count(), 1);
        assert_eq!(a.iter().filter(|x| *x == "-netdev").count(), 1);
    }

    #[test]
    fn block_devices_are_detected() {
        let with = |extra: &[&str]| {
            let mut a = args();
            a.extend(strings(extra));
            block_device(&a)
        };
        assert_eq!(with(&["-drive", "file=x"]).as_deref(), Some("-drive"));
        assert_eq!(with(&["-cdrom", "x.iso"]).as_deref(), Some("-cdrom"));
        assert_eq!(
            with(&["-device", "virtio-blk-pci,drive=d"]).as_deref(),
            Some("virtio-blk-pci,drive=d")
        );
        assert_eq!(
            with(&["-device", "ide-hd,drive=d"]).as_deref(),
            Some("ide-hd,drive=d")
        );
        // A path that merely looks like a device name is not one.
        assert_eq!(with(&["-name", "nvme"]), None);
    }

    #[test]
    fn planted_bug_appears_on_the_kernel_line() {
        let mut v = vm(Path::new("/c"));
        v.forget_seq = Some(5);
        assert!(kernel_cmdline(&v).ends_with(" remus_forget_seq=5"));
    }

    #[test]
    fn option_paths_with_commas_are_refused() {
        let image = GuestImage {
            kernel: Path::new("/g,x/bzImage"),
            initrd: Path::new("/g/initrd"),
        };
        let e = guest_args(&image, &vm(Path::new("/c"))).unwrap_err();
        assert!(e.contains("must not contain ','"), "{e}");
    }

    #[test]
    fn render_quotes_only_what_needs_it() {
        let a = strings(&["qemu", "-append", "a b", "x'y", ""]);
        assert_eq!(render(&a), "qemu -append 'a b' 'x'\\''y' ''\n");
    }
}
