//! A run's artifact directory (TESTING.md "Failure artifacts"): where each
//! listed field lives in it, and the rig parameters file. Pure; the
//! scenarios read the files and call [`gaps`]. What re-judging reads is
//! `bennu-harness`'s business (`judge_run`); the rest is for reproducing
//! and debugging the run.

use std::fmt::Write as _;

use bennu_harness::{client_log, manifest, query, rig_log, verdict};

use crate::qemu;
use crate::topology as topo;

/// One TESTING.md field: the file holding it in the run directory, and
/// the start of a line that file must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub file: &'static str,
    pub line: String,
}

fn field(name: &'static str, file: &'static str, line: &str) -> Field {
    Field {
        name,
        file,
        line: line.to_string(),
    }
}

/// Evidence headers come from the harness, so a format bump cannot leave
/// this list asking for the old version.
fn header(magic: &str, version: u32) -> String {
    format!("{magic} {version}")
}

pub fn fields() -> Vec<Field> {
    vec![
        field("seed", "schedule", "seed "),
        field("schedule", "schedule", "kill-after-ack "),
        field("QEMU binary identity", "qemu", "version "),
        field("QEMU binary identity", "qemu", "path "),
        field("QEMU binary identity", "qemu", "sha256 "),
        field("guest image hash", "guest", "bzImage-sha256 "),
        field("guest image hash", "guest", "initrd-sha256 "),
        field("kernel version (guest)", "guest", "kernel-release "),
        field("kernel version (host)", "params", "host-kernel "),
        field("rig parameters", "params", PARAMS_HEADER),
        field("rig and checker build", "params", "bennu-commit "),
        field(
            "client log",
            "client.log",
            &header(client_log::MAGIC, client_log::VERSION),
        ),
        field(
            "rig log",
            "rig.log",
            &header(rig_log::MAGIC, rig_log::VERSION),
        ),
        field(
            "rig manifest",
            "manifest",
            &header(manifest::MAGIC, manifest::VERSION),
        ),
        field("captures", "capture/summary", "two-emitters "),
        field(
            "verdict",
            "verdict",
            &header(verdict::MAGIC, verdict::VERSION),
        ),
    ]
}

/// Every field of [`fields`], and every per-link capture, that the run
/// directory lacks, one line each. `read` returns a text file by its path
/// relative to the run directory (`None` if missing or unreadable);
/// `exists` says whether a (binary) capture file is there. With `query`
/// (a run that promoted a node), the query result is required too.
pub fn gaps(
    read: impl Fn(&str) -> Option<String>,
    exists: impl Fn(&str) -> bool,
    query: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut fields = fields();
    if query {
        fields.push(field(
            "query result",
            "query",
            &header(query::MAGIC, query::VERSION),
        ));
    }
    for f in fields {
        match read(f.file) {
            None => out.push(format!("{}: no {}", f.name, f.file)),
            Some(t) if !t.lines().any(|l| l.starts_with(&f.line)) => out.push(format!(
                "{}: {} has no line '{}...'",
                f.name, f.file, f.line
            )),
            Some(_) => {}
        }
    }
    for l in topo::links() {
        let f = format!("capture/{}.pcap", l.name);
        if !exists(&f) {
            out.push(format!("captures: no {f}"));
        }
    }
    out
}

const PARAMS_HEADER: &str = "bennu-rig-params 1";

/// The `params` file: what the run was configured with beyond the seed's
/// schedule, so a reader can tell two runs' setups apart.
#[derive(Debug, Clone)]
pub struct Params<'a> {
    pub scenario: &'a str,
    /// `/proc/sys/kernel/osrelease` of the host: KVM, tc and namespaces
    /// are the host kernel's.
    pub host_kernel: &'a str,
    /// `git describe --always --dirty` of this repo: the rig, the checker
    /// and the compiled-in expectations that judged the run.
    pub bennu_commit: &'a str,
    pub client_interval_ms: u64,
    pub client_reply_timeout_ms: u64,
    /// The ack after which the client holds until the rig releases it.
    pub client_hold_after_ack: Option<u64>,
}

impl Params<'_> {
    pub fn render(&self) -> String {
        let mut s = format!(
            "{PARAMS_HEADER}\nscenario {}\nhost-kernel {}\nbennu-commit {}\n\
             client-interval-ms {}\nclient-reply-timeout-ms {}\nclient-ack {}\n\
             client-hold-after-ack {}\n\
             guest-ip {}\nguest-mac {}\nguest-port {}\n\
             qemu-machine {}\nqemu-cpu {}\nqemu-ram-mib-default {}\n",
            self.scenario,
            self.host_kernel.trim(),
            self.bennu_commit.trim(),
            self.client_interval_ms,
            self.client_reply_timeout_ms,
            bennu_harness::client::ACK_POLICY,
            self.client_hold_after_ack
                .map_or("none".to_string(), |k| k.to_string()),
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
            bennu_commit: "f074720-dirty\n",
            client_interval_ms: 10,
            client_reply_timeout_ms: 1500,
            client_hold_after_ack: None,
        }
        .render();
        let mut m: BTreeMap<String, String> = [
            ("schedule", "bennu-schedule 1\nseed 1\nkill-after-ack 12\n"),
            (
                "qemu",
                "path /q\nversion QEMU emulator version 11.1.4\nsha256 ef\n",
            ),
            (
                "guest",
                "path /g\nkernel-release 6.18.67\nbzImage-sha256 ab\ninitrd-sha256 cd\n",
            ),
            ("client.log", "bennu-client-log 2\n"),
            ("rig.log", "bennu-rig-log 3\n"),
            ("manifest", "bennu-manifest 2\n"),
            ("capture/summary", "# x\ntwo-emitters none\n"),
            ("verdict", "bennu-verdict 2\n"),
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
        gaps(|f| m.get(f).cloned(), |f| m.contains_key(f), false)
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
    fn a_promoted_run_needs_its_query_result() {
        let mut m = complete();
        let with_query =
            |m: &BTreeMap<String, String>| gaps(|f| m.get(f).cloned(), |f| m.contains_key(f), true);
        assert_eq!(with_query(&m), ["query result: no query"]);
        m.insert("query".into(), "bennu-query 1\n".into());
        assert_eq!(
            with_query(&m),
            ["query result: query has no line 'bennu-query 2...'"]
        );
        m.insert("query".into(), "bennu-query 2\nclock realtime\n".into());
        assert!(with_query(&m).is_empty());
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
    fn an_old_evidence_version_is_a_gap() {
        let mut m = complete();
        m.insert("rig.log".into(), "bennu-rig-log 1\n".into());
        assert_eq!(
            gaps_of(&m),
            ["rig log: rig.log has no line 'bennu-rig-log 3...'"]
        );
    }

    #[test]
    fn params_name_the_builds_and_every_link() {
        let p = complete()["params"].clone();
        assert!(p.contains("\nhost-kernel 6.18.0\n"), "{p}");
        assert!(p.contains("\nbennu-commit f074720-dirty\n"), "{p}");
        assert!(p.contains("\nlink primary-up primary up\n"), "{p}");
        assert!(p.contains("\nqemu-machine pc-q35-11.1\n"), "{p}");
        assert!(
            p.contains("\nclient-ack quickack\nclient-hold-after-ack none\n"),
            "{p}"
        );
    }
}
