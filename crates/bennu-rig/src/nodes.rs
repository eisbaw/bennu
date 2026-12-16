//! The rig's node agents (TASK-0137): each data node runs `bennu-rig node`
//! (`node.rs`) from a config file the rig writes into the run directory
//! (`node-<node>.conf`), its peer the other data node. The rig keeps the
//! jobs a deployment's environment would do: the tap, the tmpfs for guest
//! RAM, the witness and fence agent, link cuts and power.

use std::fs;
use std::path::{Path, PathBuf};

use crate::node::{self, Role};
use crate::poc::{RAM, RECEIVER_PORT, Supervisor};
use crate::rig::{Result, Rig, write_new};
use crate::topology::{self as topo, GUEST_IP, GUEST_MAC, PRIMARY, STANDBY};

/// What the rig configures per node.
pub(crate) struct Spec<'a> {
    pub node: &'a str,
    pub role: Role,
    /// The node's tmpfs: guest RAM, the receivers' stores, the cut file.
    pub ram_dir: &'a Path,
    pub knobs: crate::qemu::Knobs,
    /// `supervise` and `receive` options beyond the node's own.
    pub supervise: Vec<String>,
    pub receive: Vec<String>,
    /// Lines appended verbatim (`plant ignore-lease`, `unprotected-after`).
    pub extra: Vec<String>,
    /// The node's `dir` (its log and the roles' logs); `None`: the run
    /// directory.
    pub log_dir: Option<&'a Path>,
}

/// The other data node.
pub(crate) fn peer_of(node: &str) -> &'static str {
    if node == PRIMARY { STANDBY } else { PRIMARY }
}

/// `node`'s replication address: the tunnel's once the rig brought it up.
fn repl(node: &str) -> std::net::Ipv4Addr {
    crate::poc::repl_addr_of(node)
}

/// The config of `s.node` in run directory `out`. Pure but for the QEMU
/// binary and guest image it resolves.
pub(crate) fn render(rig: &Rig, out: &Path, s: &Spec) -> Result<String> {
    let (me, peer) = (repl(s.node), repl(peer_of(s.node)));
    let hb = topo::HEARTBEAT_PORT;
    let mut c = format!(
        "# bennu node config (written by the rig)\n\
         name {node}\nrole {role}\ndir {dir}\nvm-dir {out}/vm-{node}\n\
         ram-file {ram}\nram-bytes {bytes}\nstore {store}\nstatus {out}/status-{node}\n\
         listen {me}:{RECEIVER_PORT}\npeer {peer}:{RECEIVER_PORT}\n\
         heartbeat {me}:{hb}\npeer-heartbeat {peer}:{hb}\nprobe {peer}\nwitness {wit}\n\
         uplink {uplink}\nboot-line {boot}\n",
        node = s.node,
        role = s.role.word(),
        out = out.display(),
        dir = s.log_dir.unwrap_or(out).display(),
        ram = s.ram_dir.join(RAM).display(),
        bytes = s.knobs.machine.ram_bytes(),
        store = s.ram_dir.display(),
        wit = crate::fence::witness_addr(),
        uplink = topo::Segment::Up.name(),
        boot = crate::rig::GUEST_READY,
    );
    for a in rig.node_qemu_args(GUEST_IP, GUEST_MAC, s.knobs)? {
        c.push_str(&format!("qemu-arg {a}\n"));
    }
    for (key, args) in [("supervise", &s.supervise), ("receive", &s.receive)] {
        if !args.is_empty() {
            c.push_str(&format!("{key} {}\n", args.join(" ")));
        }
    }
    for l in &s.extra {
        c.push_str(&format!("{l}\n"));
    }
    Ok(c)
}

/// Write `node-<node>.conf` into `out` (once: a restarted node reads the
/// same file). Returns its path.
pub(crate) fn write(rig: &Rig, out: &Path, s: &Spec) -> Result<PathBuf> {
    let p = config_path(out, s.node);
    write_new(&p, &render(rig, out, s)?)?;
    Ok(p)
}

pub(crate) fn config_path(out: &Path, node: &str) -> PathBuf {
    out.join(format!("node-{node}.conf"))
}

/// Power on `node`: its agent from its config, stderr in the first unused
/// `node-<node>.stderr`, `-2`, ...
pub(crate) fn start(rig: &mut Rig, out: &Path, node: &str) -> Result<Supervisor> {
    let stderr = (1..)
        .map(|k| match k {
            1 => out.join(format!("node-{node}.stderr")),
            k => out.join(format!("node-{node}-{k}.stderr")),
        })
        .find(|p| !p.exists())
        .expect("an unused name");
    let child = rig.start_node(node, &config_path(out, node), &stderr)?;
    Ok(Supervisor::wrap(child, stderr))
}

/// `node-<node>.log`, the agent's own log.
pub(crate) fn log(out: &Path, node: &str) -> Result<String> {
    let p = out.join(node::log_name(node));
    fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The standby's QEMU command line is the primary's plus `-incoming
/// defer` (both start paused): the same machine on both nodes.
pub(crate) fn check_cmdlines(out: &Path) -> Result<()> {
    let cmdline = |n: &str| crate::poc::read(out, &format!("vm-{n}/qemu.cmdline"));
    let (p, s) = (cmdline(PRIMARY)?, cmdline(STANDBY)?);
    crate::scenarios::ensure(s == p.replace('\n', " -incoming defer\n"), || {
        format!("standby command line is not the primary's plus -incoming defer:\n{p}{s}")
    })
}
