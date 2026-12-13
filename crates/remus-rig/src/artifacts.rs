//! A run's artifact directory (TESTING.md "Failure artifacts"): what each
//! listed field is called in it, and the rig parameters file. Pure; the
//! scenarios read the files and call [`gaps`].
//!
//! Re-judging needs only `client.log`, `manifest`, `rig.log` (and `query`
//! when a node was promoted): `remus-harness replay --run DIR`. The rest
//! is for reproducing and debugging the run.

use std::fmt::Write as _;

use crate::qemu;
use crate::topology as topo;

/// Field of TESTING.md, file in the run directory, and the start of a line
/// that file must have for the field to be there.
pub const FIELDS: [(&str, &str, &str); 14] = [
    ("seed", "schedule", "seed "),
    ("schedule", "schedule", "kill-after-ack "),
    ("QEMU binary identity", "qemu", "version "),
    ("QEMU binary identity", "qemu", "path "),
    ("guest image hash", "guest", "bzImage-sha256 "),
    ("guest image hash", "guest", "initrd-sha256 "),
    ("kernel version (guest)", "guest", "kernel-release "),
    ("kernel version (host)", "params", "host-kernel "),
    ("rig parameters", "params", "remus-rig-params 1"),
    ("client log", "client.log", "remus-client-log 2"),
    ("rig log", "rig.log", "remus-rig-log 2"),
    ("rig manifest", "manifest", "remus-manifest 1"),
    ("captures", "capture/summary", "two-emitters "),
    ("verdict", "verdict", "remus-verdict 2"),
];

/// Every field [`FIELDS`] and the per-link captures ask for that the run
/// directory lacks, one line each. `read` returns a file's text by its path
/// relative to the run directory, `None` if it is missing or unreadable.
pub fn gaps(read: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let mut out = Vec::new();
    for (field, file, prefix) in FIELDS {
        match read(file) {
            None => out.push(format!("{field}: no {file}")),
            Some(t) if !t.lines().any(|l| l.starts_with(prefix)) => {
                out.push(format!("{field}: {file} has no line '{prefix}...'"))
            }
            Some(_) => {}
        }
    }
    for l in topo::links() {
        let f = format!("capture/{}.pcap", l.name);
        if read(&f).is_none() {
            out.push(format!("captures: no {f}"));
        }
    }
    out
}

/// The `params` file: what the run was configured with, beyond the seed's
/// schedule, so a reader can tell two runs' setups apart.
#[derive(Debug, Clone)]
pub struct Params<'a> {
    pub scenario: &'a str,
    /// `/proc/sys/kernel/osrelease` of the host: KVM, tc and namespaces
    /// are the host kernel's.
    pub host_kernel: &'a str,
    pub client_interval_ms: u64,
    pub client_reply_timeout_ms: u64,
}

impl Params<'_> {
    pub fn render(&self) -> String {
        let mut s = format!(
            "remus-rig-params 1\nscenario {}\nhost-kernel {}\n\
             client-interval-ms {}\nclient-reply-timeout-ms {}\n\
             guest-ip {}\nguest-mac {}\nguest-port {}\n\
             qemu-machine {}\nqemu-cpu {}\nqemu-ram-mib {}\n",
            self.scenario,
            self.host_kernel.trim(),
            self.client_interval_ms,
            self.client_reply_timeout_ms,
            topo::GUEST_IP,
            topo::fmt_mac(topo::GUEST_MAC),
            topo::GUEST_PORT_TCP,
            qemu::MACHINE,
            qemu::CPU,
            qemu::RAM_MIB,
        );
        for l in topo::links() {
            let _ = writeln!(s, "link {} {} {}", l.name, l.node, l.segment.name());
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn complete() -> BTreeMap<String, String> {
        let params = Params {
            scenario: "unprotected",
            host_kernel: "6.18.0\n",
            client_interval_ms: 10,
            client_reply_timeout_ms: 1500,
        }
        .render();
        let mut m: BTreeMap<String, String> = [
            ("schedule", "remus-schedule 1\nseed 1\nkill-after-ack 12\n"),
            ("qemu", "path /q\nversion QEMU emulator version 11.1.4\n"),
            (
                "guest",
                "path /g\nkernel-release 6.18.67\nbzImage-sha256 ab\ninitrd-sha256 cd\n",
            ),
            ("client.log", "remus-client-log 2\n"),
            ("rig.log", "remus-rig-log 2\n"),
            ("manifest", "remus-manifest 1\n"),
            ("capture/summary", "# x\ntwo-emitters none\n"),
            ("verdict", "remus-verdict 2\n"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        m.insert("params".into(), params);
        for l in topo::links() {
            m.insert(format!("capture/{}.pcap", l.name), String::new());
        }
        m
    }

    fn gaps_of(m: &BTreeMap<String, String>) -> Vec<String> {
        gaps(|f| m.get(f).cloned())
    }

    #[test]
    fn a_complete_directory_has_no_gaps() {
        assert_eq!(gaps_of(&complete()), Vec::<String>::new());
    }

    #[test]
    fn every_missing_file_is_named_with_its_field() {
        for file in complete().keys() {
            let mut m = complete();
            m.remove(file);
            let g = gaps_of(&m);
            assert!(!g.is_empty(), "removing {file} went unnoticed");
            assert!(g.iter().all(|l| l.contains(file.as_str())), "{file}: {g:?}");
        }
    }

    #[test]
    fn a_file_without_its_field_line_is_a_gap() {
        let mut m = complete();
        m.insert(
            "guest".into(),
            "path /g\nbzImage-sha256 ab\ninitrd-sha256 cd\n".into(),
        );
        assert_eq!(
            gaps_of(&m),
            ["kernel version (guest): guest has no line 'kernel-release ...'"]
        );
    }

    #[test]
    fn params_name_the_host_kernel_and_every_link() {
        let p = complete()["params"].clone();
        assert!(p.contains("\nhost-kernel 6.18.0\n"), "{p}");
        assert!(p.contains("\nlink primary-up primary up\n"), "{p}");
        assert!(p.contains("\nqemu-machine pc-q35-11.1\n"), "{p}");
    }
}
