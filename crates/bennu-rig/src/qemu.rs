//! The one place the QEMU command line is generated (PRD decision 3). Pure:
//! `vm.rs` runs what this returns and records it in the run artifacts.
//!
//! Pinned: versioned machine type, versioned CPU model with `enforce`, KVM
//! only (no TCG fallback), `-nodefaults -no-user-config` and an explicit
//! device list: one virtio-net NIC on a tap, one serial port to a file. No
//! block devices: the guest is RAM only (PRD non-goals), and its kernel has
//! no block layer. The q35 machine itself always has an ICH9 AHCI
//! controller; no drive is ever attached to it.
//!
//! QEMU runs with its VM directory as working directory: the console file
//! and the QMP socket are relative to it, so the command line of a VM is
//! the same on every node and in every run directory (a migration target
//! differs from its source only by `-S -incoming defer`), and the socket path stays
//! far below the 108-byte `sun_path` limit.

use std::net::Ipv4Addr;
use std::path::Path;

pub const MACHINE: &str = "pc-q35-11.1";
pub const CPU: &str = "IvyBridge-v2,enforce";
/// Default guest RAM (PRD decision 3: 128-256 MiB); [`Machine`] sets
/// another size for the scale sweep.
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

/// Serial console file, relative to the VM directory.
pub const CONSOLE: &str = "console.log";

/// One VM: the guest's identity on the network.
#[derive(Debug, Clone)]
pub struct Vm {
    pub ip: Ipv4Addr,
    pub prefix: u8,
    pub port: u16,
    pub mac: [u8; 6],
    /// Planted bug in the guest server (`bennu_forget_seq`), for negative
    /// controls only.
    pub forget_seq: Option<u64>,
    /// RAM-heavy workload in the guest (`bennu_writer`), see [`Writer`].
    pub writer: Option<Writer>,
    /// Key-value workload in the guest (`bennu_kv`), see [`Kv`].
    pub kv: Option<Kv>,
    /// The guest's marker page (`bennu_marker=1`, `bennu_wire::marker`).
    pub marker: bool,
    /// Guest UDP egress stream (`bennu_udp`), see [`Udp`].
    pub udp: Option<Udp>,
    /// Guest throughput benchmark (`bennu_bench`), see [`Bench`].
    pub bench: Option<Bench>,
}

/// Guest knobs set on the kernel line; [`Knobs::default`] is the plain
/// reference guest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Knobs {
    pub forget_seq: Option<u64>,
    pub writer: Option<Writer>,
    pub kv: Option<Kv>,
    pub marker: bool,
    pub udp: Option<Udp>,
    pub bench: Option<Bench>,
    pub machine: Machine,
}

/// The machine's size and KVM's dirty tracking. [`Machine::default`] is
/// the reference guest: [`RAM_MIB`], one vCPU, the dirty bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    pub ram_mib: u32,
    pub vcpus: u32,
    /// `-accel kvm,dirty-ring-size=N` (entries per vCPU) instead of the
    /// dirty bitmap.
    pub dirty_ring: Option<u32>,
}

impl Default for Machine {
    fn default() -> Machine {
        Machine {
            ram_mib: RAM_MIB,
            vcpus: 1,
            dirty_ring: None,
        }
    }
}

impl Machine {
    pub fn ram_bytes(&self) -> u64 {
        u64::from(self.ram_mib) << 20
    }

    /// tmpfs size limit of a directory holding this guest's RAM file, one
    /// plain copy of it (the oracle's reference) and device states. tmpfs
    /// uses pages only as written. Pure.
    pub fn tmpfs_size(&self) -> String {
        format!("{}m", 2 * u64::from(self.ram_mib) + 256)
    }
}

/// A guest thread that writes one byte into each of the next `pages`
/// pages of a `span`-page buffer every `period_ms`, wrapping at its end;
/// `threads` such threads, each on its own buffer (on an SMP guest they
/// spread over the vCPUs).
/// `span == pages`: a fixed dirty working set rewritten far faster than
/// any cut, so a batch holds it whole and squash shows as bytes per
/// checkpoint that do not grow with the gap. `span > pages`: the set
/// dirtied since the last cut grows with the gap, up to `span`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Writer {
    pub pages: u32,
    pub period_ms: u32,
    pub span: u32,
    pub threads: u32,
}

/// A guest thread that puts `ops` pseudo-random values every `period_ms`
/// into a key-value store under a Zipf key popularity (crates/bennu-guest
/// `kv.rs`): a writer closer to a real service than [`Writer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kv {
    pub ops: u32,
    pub period_ms: u32,
}

/// A guest thread that sends `count` UDP datagrams of `bytes` payload to
/// its subnet broadcast every `period_ms`: steady egress, as a tunnel
/// (WireGuard) would make, for the output queue's bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Udp {
    pub count: u32,
    pub bytes: u32,
    pub period_ms: u32,
}

/// A guest thread that never sleeps (crates/bennu-guest `bench.rs`): `Cpu`
/// spins in registers, `Mem` overwrites a `mib`-MiB buffer pass after pass.
/// Its work count, stamped on the host clock, is the guest's throughput.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bench {
    Cpu,
    Mem { mib: u32 },
}

/// Where guest RAM lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ram {
    /// QEMU's own anonymous memory.
    Private,
    /// A shared `memory-backend-file` on [`RAM_FILE`] in the VM directory
    /// (PoC-A2): the host reads and writes guest RAM through the file, and
    /// migration with `x-ignore-shared` leaves it out of the stream.
    SharedFile,
}

/// The shared RAM file, relative to the VM directory (a link the rig
/// points at a tmpfs).
pub const RAM_FILE: &str = "guest.ram";

/// How a VM starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Boot the guest image.
    Boot,
    /// Migration target: waits for `migrate-incoming` over QMP
    /// (`-incoming defer`, so migration parameters can be set first), and
    /// stays paused once loaded (`-S`) until the rig promotes it. It
    /// runs the source's RAM, so it never boots and never prints the
    /// guest's ready line.
    Incoming,
}

fn strings(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// Machine, CPU, accelerator, memory and no default devices: every QEMU
/// the rig starts begins with these, the KVM smoke check included.
pub fn machine_args(m: &Machine) -> Vec<String> {
    let mem = format!("{}M", m.ram_mib);
    let accel = match m.dirty_ring {
        None => "kvm".to_string(),
        Some(n) => format!("kvm,dirty-ring-size={n}"),
    };
    let vcpus = m.vcpus.to_string();
    strings(&[
        "-machine",
        MACHINE,
        "-cpu",
        CPU,
        "-accel",
        &accel,
        "-smp",
        &vcpus,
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

/// Boot parameters; `bennu_*` reach the guest's init as environment
/// variables (crates/bennu-guest). They take effect only on a fresh boot:
/// a migration target runs the source's RAM, so a planted bug must be
/// planted on the VM that boots.
pub fn kernel_cmdline(vm: &Vm) -> String {
    let mut s = format!(
        "console=ttyS0 quiet panic=-1 bennu_ip={}/{} bennu_port={}",
        vm.ip, vm.prefix, vm.port
    );
    if let Some(seq) = vm.forget_seq {
        s.push_str(&format!(" bennu_forget_seq={seq}"));
    }
    if let Some(w) = vm.writer {
        s.push_str(&format!(" bennu_writer={}:{}", w.pages, w.period_ms));
        if w.span != w.pages || w.threads != 1 {
            s.push_str(&format!(":{}", w.span));
        }
        if w.threads != 1 {
            s.push_str(&format!(":{}", w.threads));
        }
    }
    if let Some(k) = vm.kv {
        s.push_str(&format!(" bennu_kv={}:{}", k.ops, k.period_ms));
    }
    if let Some(u) = vm.udp {
        s.push_str(&format!(
            " bennu_udp={}:{}:{}",
            u.count, u.bytes, u.period_ms
        ));
    }
    if vm.marker {
        s.push_str(" bennu_marker=1");
    }
    match vm.bench {
        None => {}
        Some(Bench::Cpu) => s.push_str(" bennu_bench=cpu"),
        Some(Bench::Mem { mib }) => s.push_str(&format!(" bennu_bench=mem:{mib}")),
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

/// The full argument list (without the binary) of a guest VM, to be run in
/// its VM directory.
pub fn guest_args(
    image: &GuestImage,
    vm: &Vm,
    machine: &Machine,
    start: Start,
    ram: Ram,
) -> Result<Vec<String>, String> {
    let mac = crate::topology::fmt_mac(vm.mac);
    let mut a = machine_args(machine);
    if ram == Ram::SharedFile {
        let m = a
            .iter()
            .position(|x| x == MACHINE)
            .expect("machine_args names the machine");
        a[m] = format!("{MACHINE},memory-backend=ram0");
        a.extend([
            "-object".to_string(),
            format!(
                "memory-backend-file,id=ram0,size={}M,mem-path={RAM_FILE},share=on",
                machine.ram_mib
            ),
        ]);
    }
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
        &format!("file,id=console,path={CONSOLE}"),
        "-serial",
        "chardev:console",
        "-qmp",
        &format!("unix:{},server=on,wait=off", crate::qmp::SOCKET),
        // The checkpoint supervisor's own monitor (a separate process).
        "-qmp",
        &format!("unix:{},server=on,wait=off", crate::qmp::SUPERVISOR_SOCKET),
        // The output gate's monitor (filter-bennu), driven by the supervisor.
        "-qmp",
        &format!("unix:{},server=on,wait=off", crate::qmp::GATE_SOCKET),
        // The heartbeat's liveness query (`supervisor.rs`).
        "-qmp",
        &format!("unix:{},server=on,wait=off", crate::qmp::LIVENESS_SOCKET),
        // The output queue's waterlevel (`waterlevel.rs`).
        "-qmp",
        &format!("unix:{},server=on,wait=off", crate::qmp::QUEUE_SOCKET),
    ]));
    if start == Start::Incoming {
        a.extend(strings(&["-S", "-incoming", "defer"]));
    }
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

    fn vm() -> Vm {
        Vm {
            ip: Ipv4Addr::new(10, 0, 0, 100),
            prefix: 24,
            port: 7000,
            mac: [0x52, 0x54, 0, 0, 0, 0x64],
            forget_seq: None,
            writer: None,
            kv: None,
            marker: false,
            udp: None,
            bench: None,
        }
    }

    fn args_of(start: Start) -> Vec<String> {
        let image = GuestImage {
            kernel: Path::new("/g/bzImage"),
            initrd: Path::new("/g/initrd"),
        };
        guest_args(&image, &vm(), &Machine::default(), start, Ram::Private).unwrap()
    }

    fn args() -> Vec<String> {
        args_of(Start::Boot)
    }

    /// Stock migration needs the target's machine, devices and options to
    /// match the source's: the only difference allowed is the target's
    /// start mode, paused and incoming.
    #[test]
    fn a_migration_target_differs_from_its_source_only_by_its_start_mode() {
        let (boot, target) = (args_of(Start::Boot), args_of(Start::Incoming));
        assert_eq!(target[..boot.len()], boot[..]);
        assert_eq!(target[boot.len()..], ["-S", "-incoming", "defer"]);
        assert!(!boot.iter().any(|a| a == "-incoming" || a == "-S"));
        // Nothing names a run or a node: the only absolute paths are the
        // guest image's.
        let abs: Vec<&String> = boot
            .iter()
            .filter(|a| a.starts_with('/') || a.contains("=/"))
            .collect();
        assert_eq!(abs, ["/g/bzImage", "/g/initrd"]);
    }

    #[test]
    fn qmp_and_console_are_relative_to_the_vm_directory() {
        let a = args();
        let qmp: Vec<&String> = a
            .iter()
            .zip(a.iter().skip(1))
            .filter(|(o, _)| *o == "-qmp")
            .map(|(_, v)| v)
            .collect();
        assert_eq!(
            qmp,
            [
                "unix:qmp.sock,server=on,wait=off",
                "unix:supervisor.sock,server=on,wait=off",
                "unix:gate.sock,server=on,wait=off",
                "unix:liveness.sock,server=on,wait=off",
                "unix:queue.sock,server=on,wait=off"
            ]
        );
        assert_eq!(value_of(&a, "-chardev"), "file,id=console,path=console.log");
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
            "console=ttyS0 quiet panic=-1 bennu_ip=10.0.0.100/24 bennu_port=7000"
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

    /// PoC-A2: RAM in a shared file, the same relative path on every node,
    /// and a target still differs from its source only by its start mode.
    #[test]
    fn shared_ram_is_a_relative_memory_backend_file() {
        let image = GuestImage {
            kernel: Path::new("/g/bzImage"),
            initrd: Path::new("/g/initrd"),
        };
        let shared =
            |s| guest_args(&image, &vm(), &Machine::default(), s, Ram::SharedFile).unwrap();
        let (boot, target) = (shared(Start::Boot), shared(Start::Incoming));
        assert_eq!(
            value_of(&boot, "-machine"),
            "pc-q35-11.1,memory-backend=ram0"
        );
        assert_eq!(
            value_of(&boot, "-object"),
            "memory-backend-file,id=ram0,size=128M,mem-path=guest.ram,share=on"
        );
        assert_eq!(target[..boot.len()], boot[..]);
        assert_eq!(target[boot.len()..], ["-S", "-incoming", "defer"]);
        assert!(!args().iter().any(|a| a == "-object"));
    }

    #[test]
    fn planted_bug_appears_on_the_kernel_line() {
        let mut v = vm();
        v.forget_seq = Some(5);
        assert!(kernel_cmdline(&v).ends_with(" bennu_forget_seq=5"));
        v.writer = Some(Writer {
            pages: 1024,
            period_ms: 10,
            span: 1024,
            threads: 1,
        });
        assert!(kernel_cmdline(&v).ends_with(" bennu_forget_seq=5 bennu_writer=1024:10"));
        v.marker = true;
        assert!(kernel_cmdline(&v).ends_with(" bennu_writer=1024:10 bennu_marker=1"));
        v.writer = Some(Writer {
            pages: 16,
            period_ms: 10,
            span: 8192,
            threads: 1,
        });
        assert!(kernel_cmdline(&v).ends_with(" bennu_writer=16:10:8192 bennu_marker=1"));
        v.writer = Some(Writer {
            pages: 16,
            period_ms: 10,
            span: 16,
            threads: 4,
        });
        assert!(kernel_cmdline(&v).ends_with(" bennu_writer=16:10:16:4 bennu_marker=1"));
        v.bench = Some(Bench::Mem { mib: 512 });
        assert!(kernel_cmdline(&v).ends_with(" bennu_marker=1 bennu_bench=mem:512"));
        v.bench = Some(Bench::Cpu);
        assert!(kernel_cmdline(&v).ends_with(" bennu_marker=1 bennu_bench=cpu"));
    }

    #[test]
    fn machine_size_and_dirty_ring_reach_the_command_line() {
        let image = GuestImage {
            kernel: Path::new("/g/bzImage"),
            initrd: Path::new("/g/initrd"),
        };
        let m = Machine {
            ram_mib: 8192,
            vcpus: 4,
            dirty_ring: Some(4096),
        };
        let a = guest_args(&image, &vm(), &m, Start::Boot, Ram::SharedFile).unwrap();
        assert_eq!(value_of(&a, "-m"), "8192M");
        assert_eq!(value_of(&a, "-smp"), "4");
        assert_eq!(value_of(&a, "-accel"), "kvm,dirty-ring-size=4096");
        assert_eq!(
            value_of(&a, "-object"),
            "memory-backend-file,id=ram0,size=8192M,mem-path=guest.ram,share=on"
        );
        assert_eq!(m.tmpfs_size(), "16640m");
        assert_eq!(Machine::default().tmpfs_size(), "512m");
        assert_eq!(value_of(&args(), "-smp"), "1");
    }

    #[test]
    fn option_paths_with_commas_are_refused() {
        let image = GuestImage {
            kernel: Path::new("/g,x/bzImage"),
            initrd: Path::new("/g/initrd"),
        };
        let e = guest_args(
            &image,
            &vm(),
            &Machine::default(),
            Start::Boot,
            Ram::Private,
        )
        .unwrap_err();
        assert!(e.contains("must not contain ','"), "{e}");
    }

    #[test]
    fn render_quotes_only_what_needs_it() {
        let a = strings(&["qemu", "-append", "a b", "x'y", ""]);
        assert_eq!(render(&a), "qemu -append 'a b' 'x'\\''y' ''\n");
    }
}
