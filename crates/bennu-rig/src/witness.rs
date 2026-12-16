//! Witness and fence agent (PRD milestone 4, open decision 2): at most one
//! node serves under a partition.
//!
//! The witness (`bennu-rig witness`, its own process in the witness
//! namespace) holds one lease, `(term, holder)`: the node that may serve
//! the guest under that term. A standby whose detector fired asks for the
//! next term with `claim <T> <node>`, carrying the term it knows. The
//! witness grants `T+1` only if `T` is its current term; before granting
//! it fences the holder of `T` through the fence agent and waits for the
//! agent's confirmation. No confirmation within the fence timeout: it
//! refuses and keeps the lease (fail closed). The lease is written to the
//! state file and synced before the grant is answered, so a restarted
//! witness never grants the same term twice ([`store`]: one data sync of a
//! slot in place, TASK-0094). Each connection
//! is served on a thread of its own with a short read timeout
//! ([`REQUEST_TIMEOUT`]), so a silent client delays nobody; claims are
//! decided one at a time, so two claims never race, and a `lease` read
//! never waits for a claim's fence (TASK-0165).
//!
//! A claim from the node that already holds `T+1`, carrying `T`, is
//! answered with the same grant again: a standby whose reply was lost
//! retries with the term it knows. It confers nothing new.
//!
//! The fence agent (`bennu-rig fence-agent`, in the switch namespace)
//! stands in for a switch-port, SDN or BMC fence: on `fence <node>` it
//! cuts the node's switch ports (the rig's `tc` drop), reports the cut on
//! stdout to the rig, which logs `link-down` per link and `fence <node>`
//! in `rig.log` and answers `logged <node>` on its stdin; only then does
//! the agent confirm `fenced <node>` to the witness. So the `fence` line
//! always precedes the grant, and the promotion it allows.
//!
//! Wire (TCP, one request line, one reply line, then close):
//! - witness: `claim <T> <node> [uplink up|down]` -> `granted <T'>` |
//!   `refused <reason>` (the claimant's client uplink carrier, TASK-0132:
//!   a claim for another node's term is granted only with `uplink up`);
//!   `lease` -> `lease <T> <holder>` (TASK-0093: a standby whose stream
//!   ended learns that its term is behind; a new standby takes the
//!   current term for its hello, TASK-0143);
//! - fence agent: `fence <node>` -> `fenced <node>` | `error <text>`.
//!
//! Unauthenticated, like the heartbeats (a rig stand-in, not a protocol
//! for a hostile network).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use bennu_harness::text::now_ns;

use crate::rig::Result;
use crate::topology as topo;

/// Port of the witness on its witness-segment address.
pub const WITNESS_PORT: u16 = 4450;
/// Port of the fence agent on the switch's witness-segment address.
pub const FENCE_AGENT_PORT: u16 = 4451;
pub use crate::timers::{FENCE_TIMEOUT, HOLDER_TIMEOUT};
/// The planted grant-before-fence: how long after the grant the fence
/// follows, so the grantee's promotion lands before it.
pub const PLANT_FENCE_DELAY: Duration = Duration::from_millis(500);

const STATE_MAGIC: &str = "bennu-witness-state 1";

/// The witness's one piece of state: who may serve, under which term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub term: u64,
    pub holder: String,
}

/// What the witness does with a claim. Pure decision; the fence and the
/// write of the new lease are the IO around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Fence `holder`, then grant `term` to the claimant.
    FenceThenGrant {
        holder: String,
        term: u64,
    },
    /// The claimant already holds `term`: answer the grant again.
    Regrant(u64),
    /// The holder itself asks for the next term: it serves on alone, its
    /// standby lost (PRD decision 15). Nobody is fenced: the standby's
    /// claims carry the old term from now on and are refused.
    Sole(u64),
    Refuse(String),
}

/// A claim: the term the claimant knows, its name, and its client
/// uplink's carrier as it reads it (`None`: not said).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub term: u64,
    pub node: String,
    pub uplink: Option<bool>,
}

/// The witness's answer to `claim` under `lease`, given how long ago the
/// witness itself last heard the holder alive (`None`: never, since it
/// started) and the timeout after which it takes that silence for
/// failure (PRD decision 15). Pure.
///
/// The next term goes only to a non-holder carrying the current term,
/// and only once the witness has not heard the holder for `timeout`: two
/// observers on two paths must agree. A witness that never heard the
/// holder refuses (fail closed: its silence is no evidence). A retry of
/// the claimant already granted is answered again whatever was heard: it
/// confers nothing new. The holder asking for the next term with the
/// current one gets it at once, without a fence ([`Decision::Sole`]): it
/// is alive, it asks, and a standby that missed the change can never be
/// granted (its claims carry the old term). Another node's claim needs its
/// uplink up (TASK-0132): a standby cut from the clients too would only
/// turn the primary's outage into its own.
pub fn decide(
    lease: &Lease,
    claim: &Claim,
    holder_heard_age: Option<Duration>,
    timeout: Duration,
) -> Decision {
    let (t, node) = (claim.term, claim.node.as_str());
    if t + 1 == lease.term && node == lease.holder {
        return Decision::Regrant(lease.term);
    }
    if t == lease.term && node == lease.holder {
        return Decision::Sole(lease.term + 1);
    }
    if t != lease.term {
        return Decision::Refuse(format!(
            "stale-term claim {t} {node}, lease term {} holder {}",
            lease.term, lease.holder
        ));
    }
    match claim.uplink {
        Some(true) => {}
        Some(false) => return Decision::Refuse(format!("uplink-down {node}")),
        None => return Decision::Refuse(format!("no-uplink {node}")),
    }
    match holder_heard_age {
        None => Decision::Refuse(format!("holder-never-heard {}", lease.holder)),
        Some(age) if age < timeout => Decision::Refuse(format!(
            "holder-heard {} {HEARD_US} {}",
            lease.holder,
            age.as_micros()
        )),
        Some(_) => Decision::FenceThenGrant {
            holder: lease.holder.clone(),
            term: lease.term + 1,
        },
    }
}

/// The key before the holder's last-heard age in a refusal.
pub const HEARD_US: &str = "age-us";

/// The holder's last-heard age a refusal carries, if any: a claimant
/// waits until the witness's own timeout can have passed. Pure.
fn refused_age(reason: &str) -> Option<Duration> {
    let mut w = reason.split(' ');
    w.by_ref().find(|&k| k == HEARD_US)?;
    w.next()?.parse().ok().map(Duration::from_micros)
}

/// The witness's lease term a stale-term refusal names: the claimant is
/// behind it (another node was granted, or the holder went sole). Pure.
fn stale_lease_term(reason: &str) -> Option<u64> {
    let rest = reason.strip_prefix("stale-term ")?;
    let mut w = rest.split(' ');
    w.by_ref().find(|&k| k == "term")?;
    w.next()?.parse().ok()
}

impl Lease {
    pub fn render(&self) -> String {
        format!(
            "{STATE_MAGIC}\nterm {}\nholder {}\n",
            self.term, self.holder
        )
    }

    pub fn parse(text: &str) -> Result<Lease> {
        let mut l = text.lines();
        if l.next() != Some(STATE_MAGIC) {
            return Err(format!("witness state: not '{STATE_MAGIC}'"));
        }
        let mut field = |k: &str| -> Result<String> {
            l.next()
                .and_then(|x| x.strip_prefix(k))
                .and_then(|x| x.strip_prefix(' '))
                .map(str::to_string)
                .ok_or_else(|| format!("witness state: no '{k}' line"))
        };
        let term = field("term")?;
        let holder = field("holder")?;
        if l.next().is_some() || !text.ends_with('\n') {
            return Err("witness state: trailing or truncated content".into());
        }
        Ok(Lease {
            term: term
                .parse()
                .map_err(|e| format!("witness state term '{term}': {e}"))?,
            holder: bennu_harness::text::parse_name(&holder)
                .map_err(|e| format!("witness state holder: {e}"))?,
        })
    }
}

/// A claim request line. Pure.
pub fn parse_claim(line: &str) -> Result<Claim> {
    let w = line.trim_end().split(' ').collect::<Vec<_>>();
    let (t, node, uplink) = match w[..] {
        ["claim", t, node] => (t, node, None),
        ["claim", t, node, "uplink", "up"] => (t, node, Some(true)),
        ["claim", t, node, "uplink", "down"] => (t, node, Some(false)),
        _ => return Err(format!("not a claim: '{}'", line.trim_end())),
    };
    Ok(Claim {
        term: t.parse().map_err(|e| format!("claim term '{t}': {e}"))?,
        node: bennu_harness::text::parse_name(node)?,
        uplink,
    })
}

/// A claim's request line. Pure.
pub fn claim_line(term: u64, node: &str, uplink: Option<bool>) -> String {
    match uplink {
        None => format!("claim {term} {node}"),
        Some(u) => format!(
            "claim {term} {node} uplink {}",
            if u { "up" } else { "down" }
        ),
    }
}

/// The witness's reply to a claim, as the claimant reads it. Pure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Granted(u64),
    Refused(Refusal),
}

/// A refused claim, its fields read once from the reason ([`decide`]'s
/// text): decisions use the fields, logs the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub why: String,
    /// A stale-term refusal: the lease's term, past the claimant's.
    pub stale_lease: Option<u64>,
    /// The holder's last-heard age, if the witness heard it lately.
    pub holder_age: Option<Duration>,
}

impl Refusal {
    /// Pure.
    pub fn parse(why: &str) -> Refusal {
        Refusal {
            why: why.to_string(),
            stale_lease: stale_lease_term(why),
            holder_age: refused_age(why),
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

pub fn parse_reply(line: &str) -> Result<Reply> {
    let line = line.trim_end();
    if let Some(t) = line.strip_prefix("granted ") {
        return Ok(Reply::Granted(
            t.parse().map_err(|e| format!("granted term '{t}': {e}"))?,
        ));
    }
    line.strip_prefix("refused ")
        .map(|r| Reply::Refused(Refusal::parse(r)))
        .ok_or_else(|| format!("not a witness reply: '{line}'"))
}

// ---- witness IO -----------------------------------------------------------

/// Witness options (`bennu-rig witness`).
#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub state: PathBuf,
    pub log: PathBuf,
    pub fence_agent: SocketAddr,
    /// The lease of a witness that has no state file yet: term 1.
    pub init_holder: String,
    pub fence_timeout: Duration,
    /// Planted: grant first, fence [`PLANT_FENCE_DELAY`] later.
    pub plant_grant_before_fence: bool,
    /// How long the witness must not have heard the holder before it
    /// grants a claim ([`decide`]).
    pub holder_timeout: Duration,
    /// Planted: grant on the claim alone, whatever was heard.
    pub plant_grant_on_claim: bool,
}

/// The lease from `path`, or, if there is none, `init` written there.
/// Returns the lease and whether it was restored.
fn load_or_init(path: &Path, init: &Lease) -> Result<(Lease, bool)> {
    match fs::read(path) {
        Ok(bytes) => Ok((
            read_state(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
            true,
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            create_state(path, init)?;
            Ok((init.clone(), false))
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The state file: two fixed [`SLOT`]-byte slots, each a rendered lease,
/// a `crc <crc32c of the lease text>` line and zero padding. Term T lives
/// in slot T mod 2, so writing the next term never touches the slot of
/// the current one: a write torn by a power loss leaves the current
/// lease readable, and the torn slot fails its CRC. The file never
/// changes size or name after it is made, so a lease write is one
/// `pwrite` and one data sync: no rename, no directory sync (on the dev
/// host's ZFS that halved the sync cost of a grant, TASK-0094).
pub const SLOT: usize = 256;

/// One slot's bytes for `lease`. Pure.
fn render_slot(lease: &Lease) -> Result<[u8; SLOT]> {
    let text = lease.render();
    let rec = format!(
        "{text}crc {:08x}\n",
        bennu_wire::crc32c::crc32c(text.as_bytes())
    );
    let mut slot = [0u8; SLOT];
    slot.get_mut(..rec.len())
        .ok_or_else(|| {
            format!(
                "witness state: lease of {} bytes does not fit a slot",
                rec.len()
            )
        })?
        .copy_from_slice(rec.as_bytes());
    Ok(slot)
}

/// The lease of one slot, if it is whole (its CRC matches). Pure.
fn read_slot(slot: &[u8]) -> Option<Lease> {
    let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
    let text = std::str::from_utf8(&slot[..end]).ok()?;
    let (lease, crc) = text.strip_suffix('\n')?.rsplit_once("\ncrc ")?;
    let lease = format!("{lease}\n");
    (u32::from_str_radix(crc, 16).ok()? == bennu_wire::crc32c::crc32c(lease.as_bytes()))
        .then(|| Lease::parse(&lease).ok())
        .flatten()
}

/// The lease a state file holds: the whole slot of the higher term
/// (`witness-state/lease` in a rig run). Pure.
pub fn read_state(bytes: &[u8]) -> Result<Lease> {
    if bytes.len() != 2 * SLOT {
        return Err(format!(
            "witness state: {} bytes, want {}",
            bytes.len(),
            2 * SLOT
        ));
    }
    let (a, b) = bytes.split_at(SLOT);
    match (read_slot(a), read_slot(b)) {
        (Some(x), Some(y)) => Ok(if y.term > x.term { y } else { x }),
        (Some(x), None) | (None, Some(x)) => Ok(x),
        (None, None) => Err("witness state: no whole slot".into()),
    }
}

/// Make the state file holding `lease`: staged whole, synced, renamed,
/// directory synced, so it exists at its full size from then on.
fn create_state(path: &Path, lease: &Lease) -> Result<()> {
    let mut bytes = vec![0u8; 2 * SLOT];
    let at = slot_of(lease.term);
    bytes[at..at + SLOT].copy_from_slice(&render_slot(lease)?);
    let staging = path.with_extension("staging");
    let mut f = File::create(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    f.write_all(&bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("{}: {e}", staging.display()))?;
    fs::rename(&staging, path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| format!("{}: fsync: {e}", dir.display()))
}

/// The byte offset of term `term`'s slot.
fn slot_of(term: u64) -> usize {
    usize::from(term % 2 == 1) * SLOT
}

/// Write `lease` into its slot of the state file in place and sync the
/// data ([`SLOT`]); returns once it is durable. The other slot, the
/// current lease, is not touched.
fn store(path: &Path, lease: &Lease) -> Result<()> {
    use std::os::unix::fs::FileExt;
    let f = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all_at(&render_slot(lease)?, slot_of(lease.term) as u64)
        .and_then(|()| f.sync_data())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// When the witness last knew each node alive, on its own clock (PRD
/// decision 15): the primary's supervisor sends its heartbeats here too
/// (UDP, on the witness's address and port). A heartbeat counts from its
/// arrival minus the QEMU stall it reports ([`crate::detect::Stall`]), so
/// a supervisor that keeps sending for a hung QEMU does not keep it
/// alive. The node is the one whose link has the sender's address. In
/// memory only: a restarted witness has heard nobody. A heartbeat that
/// says the primary steps down ([`crate::detect::notice`]: QEMU gone,
/// TASK-0133, or its client uplink down, TASK-0183) makes the node long
/// silent at once, and beats its sender stamped no later are
/// ignored (two sender threads: their datagrams may cross).
#[derive(Debug, Clone, Default)]
pub struct Heard(Arc<Mutex<BTreeMap<String, Seen>>>);

/// What [`Heard`] keeps per node: when it was last known alive (ns, 0:
/// gone), and the sender stamp of its newest gone heartbeat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    pub alive: u64,
    pub gone_sent: Option<u64>,
}

/// Record heartbeat `datagram` from `from`, read at `now`, in `alive`:
/// returns the node and whether it was its first. Pure.
pub fn record(
    alive: &mut BTreeMap<String, Seen>,
    datagram: &[u8],
    from: IpAddr,
    now: u64,
) -> Result<(String, bool)> {
    let (_, sent_t, stall_us, _) = crate::detect::parse(datagram)?;
    let node = match from {
        IpAddr::V4(ip) => topo::node_at(ip),
        IpAddr::V6(_) => None,
    }
    .ok_or_else(|| format!("heartbeat from {from}: no node has that address"))?;
    let t = now.saturating_sub(stall_us.saturating_mul(1000));
    let first = !alive.contains_key(node);
    let e = alive.entry(node.to_string()).or_default();
    if crate::detect::notice(stall_us).is_some() {
        e.alive = 0;
        e.gone_sent = e.gone_sent.max(Some(sent_t));
    } else if e.gone_sent.is_none_or(|g| sent_t > g) {
        e.alive = e.alive.max(t);
    }
    Ok((node.to_string(), first))
}

impl Heard {
    /// Listen for heartbeats on `listen` (UDP) from a thread of its own;
    /// a node's first heartbeat and every datagram that is not one are
    /// logged to `log`.
    fn start(listen: SocketAddr, log: &Path) -> Result<Heard> {
        let sock = UdpSocket::bind(listen).map_err(|e| format!("bind udp {listen}: {e}"))?;
        let mut log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(log)
            .map_err(|e| format!("{}: {e}", log.display()))?;
        let heard = Heard::default();
        let alive = Arc::clone(&heard.0);
        thread::spawn(move || {
            let mut buf = [0u8; 128];
            loop {
                let line = match sock.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        let now = now_ns();
                        let mut a = alive.lock().unwrap_or_else(|e| e.into_inner());
                        match record(&mut a, &buf[..n], from.ip(), now) {
                            Ok((node, true)) => Some(format!("heard {node} first from {from}")),
                            Ok(_) => None,
                            Err(e) => Some(format!("heartbeat-ignored {e}")),
                        }
                    }
                    Err(e) => Some(format!("heartbeat-recv-error {e}")),
                };
                if let Some(l) = line
                    && let Err(e) = log.write_all(format!("{} {l}\n", now_ns()).as_bytes())
                {
                    eprintln!("bennu-rig witness: log: {e}");
                }
            }
        });
        Ok(heard)
    }

    /// How long ago `node` was last known alive (`None`: never heard).
    pub fn age(&self, node: &str, now: u64) -> Option<Duration> {
        let a = self.0.lock().unwrap_or_else(|e| e.into_inner());
        a.get(node)
            .map(|s| Duration::from_nanos(now.saturating_sub(s.alive)))
    }
}

/// How long a connection may take to send its request line. Clients send
/// it right after connecting; this only bounds a silent one's thread.
pub const REQUEST_TIMEOUT: Duration = Duration::from_millis(250);

/// What the connection threads share.
struct Shared {
    cfg: Config,
    /// The lease, locked only to read or replace it: a `lease` request
    /// never waits behind a claim's fence.
    lease: Mutex<Lease>,
    /// Held for a claim's whole decision: claims never race.
    claims: Mutex<()>,
    log: Mutex<File>,
    heard: Heard,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn note(&self, line: &str) {
        // One write per line: a restarted witness appends to the same log.
        if let Err(e) = lock(&self.log).write_all(format!("{} {line}\n", now_ns()).as_bytes()) {
            eprintln!("bennu-rig witness: {}: {e}", self.cfg.log.display());
        }
    }

    /// One connection: one request line, one reply line.
    fn serve(&self, mut conn: TcpStream) {
        let peer = conn
            .peer_addr()
            .map_or_else(|_| "?".to_string(), |a| a.to_string());
        let mut line = String::new();
        let read = conn
            .set_read_timeout(Some(REQUEST_TIMEOUT))
            .and_then(|()| BufReader::new(&conn).read_line(&mut line));
        if let Err(e) = read {
            self.note(&format!("read-error {peer} {e}"));
            return;
        }
        let reply = match parse_claim(&line) {
            Err(_) if line.trim_end() == "lease" => {
                let l = lock(&self.lease);
                format!("lease {} {}", l.term, l.holder)
            }
            Err(e) => format!("refused bad-request {e}"),
            Ok(claim) => {
                let _one = lock(&self.claims);
                let line = claim_line(claim.term, &claim.node, claim.uplink);
                self.note(&format!("{line} from {peer}"));
                let mut lease = lock(&self.lease).clone();
                let age = self.heard.age(&lease.holder, now_ns());
                let r = answer(&self.cfg, &mut lease, &claim, age, &mut |l: &str| {
                    self.note(l)
                });
                *lock(&self.lease) = lease;
                r
            }
        };
        self.note(&format!("reply {reply}"));
        if let Err(e) = conn.write_all(format!("{reply}\n").as_bytes()) {
            self.note(&format!("write-error {peer} {e}"));
        }
    }
}

/// Serve requests forever, each connection on its own thread. Prints
/// `listening <addr> term <T> holder <h> restored|new` on stdout once bound.
pub fn run(cfg: &Config) -> Result<()> {
    let init = Lease {
        term: 1,
        holder: cfg.init_holder.clone(),
    };
    let (lease, restored) = load_or_init(&cfg.state, &init)?;
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&cfg.log)
        .map_err(|e| format!("{}: {e}", cfg.log.display()))?;
    let listener =
        TcpListener::bind(cfg.listen).map_err(|e| format!("bind {}: {e}", cfg.listen))?;
    let heard = Heard::start(cfg.listen, &cfg.log)?;
    let how = if restored { "restored" } else { "new" };
    let shared = Arc::new(Shared {
        cfg: cfg.clone(),
        lease: Mutex::new(lease.clone()),
        claims: Mutex::new(()),
        log: Mutex::new(log),
        heard,
    });
    shared.note(&format!(
        "start term {} holder {} {how}",
        lease.term, lease.holder
    ));
    println!(
        "listening {} term {} holder {} {how}",
        cfg.listen, lease.term, lease.holder
    );
    io::stdout().flush().map_err(|e| e.to_string())?;
    for conn in listener.incoming() {
        match conn {
            Ok(c) => {
                let s = Arc::clone(&shared);
                thread::spawn(move || s.serve(c));
            }
            Err(e) => shared.note(&format!("accept-error {e}")),
        }
    }
    Err("witness: listener ended".into())
}

/// Decide a claim and do what the decision says; returns the reply line.
/// The lease changes only once the fence is confirmed and the new lease
/// is stored.
fn answer(
    cfg: &Config,
    lease: &mut Lease,
    claim: &Claim,
    holder_heard_age: Option<Duration>,
    note: &mut impl FnMut(&str),
) -> String {
    let node = claim.node.as_str();
    // Planted: the witness's own silence is not asked.
    let age = if crate::PLANTS && cfg.plant_grant_on_claim {
        Some(Duration::MAX)
    } else {
        holder_heard_age
    };
    match decide(lease, claim, age, cfg.holder_timeout) {
        Decision::Refuse(why) => format!("refused {why}"),
        Decision::Regrant(term) => format!("granted {term}"),
        Decision::Sole(term) => {
            let next = Lease {
                term,
                holder: node.to_string(),
            };
            if let Err(e) = store(&cfg.state, &next) {
                return format!("refused store-failed {e}");
            }
            *lease = next;
            note(&format!("sole {node} term {term}"));
            format!("granted {term}")
        }
        Decision::FenceThenGrant { holder, term } => {
            let next = Lease {
                term,
                holder: node.to_string(),
            };
            if crate::PLANTS && cfg.plant_grant_before_fence {
                // Planted: the lease moves and the grant goes out before
                // the old holder is fenced.
                if let Err(e) = store(&cfg.state, &next) {
                    return format!("refused store-failed {e}");
                }
                *lease = next;
                let (agent, timeout) = (cfg.fence_agent, cfg.fence_timeout);
                let late = holder.clone();
                thread::spawn(move || {
                    thread::sleep(PLANT_FENCE_DELAY);
                    if let Err(e) = fence(agent, &late, timeout) {
                        eprintln!("bennu-rig witness: planted late fence of {late}: {e}");
                    }
                });
                note(&format!("planted-grant-before-fence {holder}"));
                return format!("granted {term}");
            }
            note(&format!("fence {holder}"));
            if let Err(e) = fence(cfg.fence_agent, &holder, cfg.fence_timeout) {
                return format!("refused fence-failed {holder}: {e}");
            }
            note(&format!("fenced {holder}"));
            if let Err(e) = store(&cfg.state, &next) {
                return format!("refused store-failed {e}");
            }
            *lease = next;
            format!("granted {term}")
        }
    }
}

/// Ask the fence agent at `agent` to fence `node`; Ok once it confirmed.
/// Every wait is bounded by `timeout` as a whole.
pub fn fence(agent: SocketAddr, node: &str, timeout: Duration) -> Result<()> {
    let reply = request(agent, &format!("fence {node}"), timeout)?;
    if reply.trim_end() == format!("fenced {node}") {
        Ok(())
    } else {
        Err(format!("fence agent: '{}'", reply.trim_end()))
    }
}

/// One request line to `to`, one reply line back, all within `timeout`.
pub fn request(to: SocketAddr, line: &str, timeout: Duration) -> Result<String> {
    let start = std::time::Instant::now();
    let mut s = TcpStream::connect_timeout(&to, timeout).map_err(|e| format!("{to}: {e}"))?;
    let left = timeout
        .saturating_sub(start.elapsed())
        .max(Duration::from_millis(1));
    s.set_read_timeout(Some(left))
        .and_then(|()| s.write_all(format!("{line}\n").as_bytes()))
        .map_err(|e| format!("{to}: {e}"))?;
    let mut reply = String::new();
    BufReader::new(&s)
        .read_line(&mut reply)
        .map_err(|e| format!("{to}: no reply to '{line}': {e}"))?;
    if reply.is_empty() {
        return Err(format!("{to}: closed without a reply to '{line}'"));
    }
    Ok(reply)
}

/// The witness's lease now (`lease`), for a standby that must know the
/// current term (TASK-0093, TASK-0143).
pub fn lease(witness: SocketAddr, timeout: Duration) -> Result<Lease> {
    parse_lease_reply(&request(witness, "lease", timeout)?)
}

/// [`lease`], asked again every 100 ms until answered or `bound` passed
/// (a witness that is starting, or a link that is coming up).
pub fn lease_within(witness: SocketAddr, bound: Duration) -> Result<Lease> {
    let deadline = std::time::Instant::now() + bound;
    loop {
        match lease(witness, Duration::from_millis(500)) {
            Ok(l) => return Ok(l),
            Err(e) if std::time::Instant::now() > deadline => {
                return Err(format!("the witness's lease: {e}"));
            }
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// The reply to `lease`. Pure.
pub fn parse_lease_reply(line: &str) -> Result<Lease> {
    match line.trim_end().split(' ').collect::<Vec<_>>()[..] {
        ["lease", t, holder] => Ok(Lease {
            term: t.parse().map_err(|e| format!("lease term '{t}': {e}"))?,
            holder: bennu_harness::text::parse_name(holder)?,
        }),
        _ => Err(format!("not a lease reply: '{}'", line.trim_end())),
    }
}

/// A claim of the term after `term`, with the claimant's uplink carrier.
pub fn claim(
    witness: SocketAddr,
    term: u64,
    node: &str,
    uplink: Option<bool>,
    timeout: Duration,
) -> Result<Reply> {
    parse_reply(&request(witness, &claim_line(term, node, uplink), timeout)?)
}

// ---- fence agent IO -------------------------------------------------------

/// Serve fence requests one at a time, forever (`bennu-rig fence-agent`,
/// in the switch namespace). Per request: cut the node's links (unless
/// `no_cut`, planted), say `cut <node> <link>...` (or `cut <node> none`)
/// on stdout, wait for `logged <node>` on stdin (the rig wrote the fence
/// into `rig.log`), then confirm `fenced <node>`.
pub fn run_fence_agent(listen: SocketAddr, no_cut: bool) -> Result<()> {
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind {listen}: {e}"))?;
    let mut stdin = io::stdin().lock();
    let mut out = io::stdout();
    writeln!(out, "listening {listen}")
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())?;
    for conn in listener.incoming() {
        let mut conn = conn.map_err(|e| format!("accept: {e}"))?;
        let mut line = String::new();
        if let Err(e) = BufReader::new(&conn).read_line(&mut line) {
            eprintln!("bennu-rig fence-agent: read: {e}");
            continue;
        }
        let reply = match fence_one(&line, no_cut, &mut stdin, &mut out) {
            Ok(node) => format!("fenced {node}"),
            Err(e) => {
                eprintln!("bennu-rig fence-agent: {e}");
                format!("error {e}")
            }
        };
        if let Err(e) = conn.write_all(format!("{reply}\n").as_bytes()) {
            eprintln!("bennu-rig fence-agent: reply: {e}");
        }
    }
    Err("fence agent: listener ended".into())
}

fn fence_one(
    line: &str,
    no_cut: bool,
    stdin: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<String> {
    let node = line
        .trim_end()
        .strip_prefix("fence ")
        .ok_or_else(|| format!("not a fence request: '{}'", line.trim_end()))?;
    let links = topo::links_of(node);
    if links.is_empty() {
        return Err(format!("unknown node '{node}'"));
    }
    let cut = if no_cut {
        "none".to_string()
    } else {
        let mut tc = Command::new("tc")
            .args(["-batch", "-"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("tc: {e}"))?;
        tc.stdin
            .take()
            .expect("piped")
            .write_all(crate::rig::cut_batch(&links).as_bytes())
            .map_err(|e| format!("tc stdin: {e}"))?;
        let o = tc.wait_with_output().map_err(|e| format!("tc: {e}"))?;
        if !o.status.success() {
            return Err(format!(
                "tc -batch failed ({}): {}",
                o.status,
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
        links.join(" ")
    };
    writeln!(out, "cut {node} {cut}")
        .and_then(|()| out.flush())
        .map_err(|e| format!("stdout: {e}"))?;
    let mut ok = String::new();
    stdin
        .read_line(&mut ok)
        .map_err(|e| format!("stdin: {e}"))?;
    if ok.trim_end() != format!("logged {node}") {
        return Err(format!(
            "the rig did not log the fence: '{}'",
            ok.trim_end()
        ));
    }
    Ok(node.to_string())
}

/// The rig's reading of the agent's `cut <node> <link>...|none` line: the
/// node and the links it cut. Pure.
pub fn parse_cut(line: &str) -> Result<(String, Vec<String>)> {
    let mut w = line.trim_end().split(' ');
    match (w.next(), w.next()) {
        (Some("cut"), Some(node)) => {
            let links: Vec<String> = w.map(str::to_string).collect();
            let links = if links == ["none"] { vec![] } else { links };
            if links.is_empty() && !line.trim_end().ends_with(" none") {
                return Err(format!("fence agent: no links in '{}'", line.trim_end()));
            }
            Ok((node.to_string(), links))
        }
        _ => Err(format!(
            "fence agent: not a cut line: '{}'",
            line.trim_end()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(term: u64, holder: &str) -> Lease {
        Lease {
            term,
            holder: holder.into(),
        }
    }

    fn claim(term: u64, node: &str) -> Claim {
        Claim {
            term,
            node: node.into(),
            uplink: Some(true),
        }
    }

    /// TASK-0132: another node's claim, the holder silent long enough, is
    /// granted only with its uplink up; the holder's sole claim and a
    /// grantee's retry need none.
    #[test]
    fn another_nodes_claim_needs_its_uplink_up() {
        let l = lease(2, "primary");
        let silent = Some(Duration::from_secs(10));
        let with = |uplink| Claim {
            uplink,
            ..claim(2, "standby")
        };
        assert_eq!(
            decide(&l, &with(Some(false)), silent, TIMEOUT),
            Decision::Refuse("uplink-down standby".into())
        );
        assert_eq!(
            decide(&l, &with(None), silent, TIMEOUT),
            Decision::Refuse("no-uplink standby".into())
        );
        assert!(matches!(
            decide(&l, &with(Some(true)), silent, TIMEOUT),
            Decision::FenceThenGrant { .. }
        ));
        let sole = Claim {
            uplink: None,
            ..claim(2, "primary")
        };
        assert_eq!(decide(&l, &sole, None, TIMEOUT), Decision::Sole(3));
        let retry = Claim {
            uplink: Some(false),
            ..claim(1, "primary")
        };
        assert_eq!(decide(&l, &retry, None, TIMEOUT), Decision::Regrant(2));
        // A stale claim is named stale whatever its uplink.
        let stale = Claim {
            uplink: Some(false),
            ..claim(1, "standby")
        };
        assert!(
            matches!(decide(&l, &stale, silent, TIMEOUT), Decision::Refuse(w) if w.starts_with("stale-term"))
        );
    }

    const TIMEOUT: Duration = Duration::from_millis(50);

    /// Every row of the table: claim term (current, older, newer, the
    /// grantee's retry) x claimant (holder, other) x heard (never, within
    /// the timeout, at it, long after).
    #[test]
    fn decides_the_full_table() {
        let ms = Duration::from_millis;
        let heard = [
            None,
            Some(ms(0)),
            Some(ms(49)),
            Some(TIMEOUT),
            Some(ms(10_000)),
        ];
        let l = lease(2, "primary");
        for h in heard {
            let silent = h.is_some_and(|a| a >= TIMEOUT);
            // The current term from a non-holder: granted only on silence.
            let d = decide(&l, &claim(2, "standby"), h, TIMEOUT);
            if silent {
                let want = Decision::FenceThenGrant {
                    holder: "primary".into(),
                    term: 3,
                };
                assert_eq!(d, want, "{h:?}");
            } else {
                let Decision::Refuse(why) = d else {
                    panic!("{h:?}: {d:?}")
                };
                match h {
                    None => assert_eq!(why, "holder-never-heard primary"),
                    Some(a) => assert_eq!(refused_age(&why), Some(a), "{why}"),
                }
            }
            // The holder asking with its own term: sole, no fence,
            // whatever was heard (PRD decision 15).
            assert_eq!(
                decide(&l, &claim(2, "primary"), h, TIMEOUT),
                Decision::Sole(3)
            );
            // Stale or future terms: refused whatever was heard, and
            // never with an age.
            for c in [
                claim(1, "standby"),
                claim(3, "standby"),
                claim(3, "primary"),
            ] {
                let d = decide(&l, &c, h, TIMEOUT);
                let Decision::Refuse(why) = d else {
                    panic!("{c:?} {h:?}: {d:?}")
                };
                assert!(
                    stale_lease_term(&why).is_some() && refused_age(&why).is_none(),
                    "{why}"
                );
            }
        }
        // After granting 3 to the standby: its retry carrying 2 gets the
        // same grant whatever was heard; the old primary carrying 2 and
        // a third node are refused.
        let g = lease(3, "standby");
        for h in heard {
            assert_eq!(
                decide(&g, &claim(2, "standby"), h, TIMEOUT),
                Decision::Regrant(3)
            );
            for c in [claim(2, "primary"), claim(2, "other")] {
                assert!(
                    matches!(decide(&g, &c, h, TIMEOUT), Decision::Refuse(_)),
                    "{c:?}"
                );
            }
        }
        // After the primary went sole at 3: its retry carrying 2 is granted
        // again; the stale standby carrying 2 is refused stale-term
        // whatever was heard (it never promotes on its old generation).
        let s = lease(3, "primary");
        for h in heard {
            assert_eq!(
                decide(&s, &claim(2, "primary"), h, TIMEOUT),
                Decision::Regrant(3)
            );
            let Decision::Refuse(why) = decide(&s, &claim(2, "standby"), h, TIMEOUT) else {
                panic!("stale standby granted")
            };
            assert!(why.starts_with("stale-term claim 2 standby"), "{why}");
        }
    }

    #[test]
    fn heartbeats_count_from_arrival_minus_the_qemu_stall() {
        let mut a = BTreeMap::new();
        let primary: IpAddr = topo::addr("primary", topo::Segment::Wit).unwrap().into();
        let beat = |stall_us| crate::detect::render(1, 0, stall_us, crate::phase::Phase::Protected);
        let ms = 1_000_000;
        assert_eq!(
            record(&mut a, beat(0).as_bytes(), primary, 100 * ms).unwrap(),
            ("primary".into(), true)
        );
        assert_eq!(a["primary"].alive, 100 * ms);
        // A hung QEMU's supervisor keeps sending: alive 250 ms before.
        record(&mut a, beat(250_000).as_bytes(), primary, 300 * ms).unwrap();
        assert_eq!(a["primary"].alive, 100 * ms);
        record(&mut a, beat(0).as_bytes(), primary, 310 * ms).unwrap();
        assert_eq!(a["primary"].alive, 310 * ms);
        // Late datagrams never move the time back; junk and strangers
        // are errors, and change nothing.
        record(&mut a, beat(20_000).as_bytes(), primary, 320 * ms).unwrap();
        assert_eq!(a["primary"].alive, 310 * ms);
        assert!(record(&mut a, b"hello", primary, 400 * ms).is_err());
        assert!(
            record(
                &mut a,
                beat(0).as_bytes(),
                "10.9.9.9".parse().unwrap(),
                400 * ms
            )
            .is_err()
        );
        assert_eq!(a.len(), 1);
        let h = Heard(Arc::new(Mutex::new(a)));
        assert_eq!(h.age("primary", 360 * ms), Some(Duration::from_millis(50)));
        assert_eq!(h.age("standby", 360 * ms), None);
    }

    #[test]
    fn a_gone_heartbeat_ends_the_holder_at_once_and_older_beats_stay_ignored() {
        let mut a = BTreeMap::new();
        let primary: IpAddr = topo::addr("primary", topo::Segment::Wit).unwrap().into();
        let beat = |sent, stall_us| {
            crate::detect::render(1, sent, stall_us, crate::phase::Phase::Protected)
        };
        let ms = 1_000_000;
        let gone = crate::detect::QEMU_GONE;
        record(&mut a, beat(99 * ms, 0).as_bytes(), primary, 100 * ms).unwrap();
        record(&mut a, beat(101 * ms, gone).as_bytes(), primary, 102 * ms).unwrap();
        let h = Heard(Arc::new(Mutex::new(a.clone())));
        // Alive at time 0: past any holder timeout on a real clock.
        assert_eq!(h.age("primary", 103 * ms), Some(Duration::from_millis(103)));
        // A beat the dying supervisor stamped before, arriving after: ignored.
        record(&mut a, beat(100 * ms, 0).as_bytes(), primary, 104 * ms).unwrap();
        assert_eq!(a["primary"].alive, 0);
        // A new supervisor on that node, sending later, is heard again.
        record(&mut a, beat(200 * ms, 0).as_bytes(), primary, 201 * ms).unwrap();
        assert_eq!(
            a["primary"],
            Seen {
                alive: 201 * ms,
                gone_sent: Some(101 * ms)
            }
        );
    }

    /// TASK-0183: an uplink notice ends the holder at once as a gone one
    /// does; a beat sent later (the carrier back) makes it alive again.
    #[test]
    fn an_uplink_notice_ends_the_holder_at_once_until_a_later_beat() {
        let mut a = BTreeMap::new();
        let primary: IpAddr = topo::addr("primary", topo::Segment::Wit).unwrap().into();
        let beat = |sent, stall_us| {
            crate::detect::render(1, sent, stall_us, crate::phase::Phase::Protected)
        };
        let ms = 1_000_000;
        record(&mut a, beat(99 * ms, 0).as_bytes(), primary, 100 * ms).unwrap();
        let down = crate::detect::UPLINK_GONE;
        record(&mut a, beat(101 * ms, down).as_bytes(), primary, 102 * ms).unwrap();
        assert_eq!(a["primary"].alive, 0);
        record(&mut a, beat(100 * ms, 0).as_bytes(), primary, 103 * ms).unwrap();
        assert_eq!(a["primary"].alive, 0);
        record(&mut a, beat(110 * ms, 0).as_bytes(), primary, 111 * ms).unwrap();
        assert_eq!(a["primary"].alive, 111 * ms);
    }

    #[test]
    fn state_round_trips_and_damage_is_refused() {
        let l = lease(7, "standby");
        assert_eq!(Lease::parse(&l.render()).unwrap(), l);
        let r = l.render();
        assert!(Lease::parse(&r[..r.len() - 1]).is_err());
        assert!(Lease::parse(&format!("{r}extra\n")).is_err());
        assert!(Lease::parse("bennu-witness-state 2\nterm 1\nholder a\n").is_err());
        assert!(Lease::parse("bennu-witness-state 1\nterm x\nholder a\n").is_err());
    }

    /// A fresh directory under target/ (build output: no cleanup).
    fn scratch(what: &str) -> PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!(
                "witness-{what}-{}-{}",
                std::process::id(),
                now_ns()
            ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// The term durability invariant across a power loss mid-write: a
    /// torn slot fails its CRC and the state reads as the lease before
    /// it, never older and never garbage. A store that wrote the next
    /// term over the current one's slot reads as the term before that.
    #[test]
    fn a_torn_slot_reads_as_the_lease_before_it() {
        let dir = scratch("torn");
        let state = dir.join("state");
        create_state(&state, &lease(1, "primary")).unwrap();
        for t in 2..=5 {
            store(
                &state,
                &lease(t, if t % 2 == 0 { "standby" } else { "primary" }),
            )
            .unwrap();
            assert_eq!(read_state(&fs::read(&state).unwrap()).unwrap().term, t);
        }
        // Term 6 torn mid-record: written through its term, the rest of
        // the slot still term 4's (the same holder, so only the CRC tells).
        let mut bytes = fs::read(&state).unwrap();
        let six = render_slot(&lease(6, "standby")).unwrap();
        let tear = "bennu-witness-state 1\nterm 6".len();
        let at = slot_of(6);
        bytes[at..at + tear].copy_from_slice(&six[..tear]);
        assert_eq!(
            read_slot(&bytes[at..at + SLOT]),
            None,
            "the tear is a real one"
        );
        assert_eq!(read_state(&bytes).unwrap(), lease(5, "primary"));
        // Both slots torn: refused, not guessed.
        bytes[SLOT..SLOT + 4].copy_from_slice(b"xxxx");
        bytes[..4].copy_from_slice(b"xxxx");
        assert!(read_state(&bytes).is_err());
        assert!(
            read_state(&bytes[..SLOT]).is_err(),
            "a short file is refused"
        );
    }

    /// TASK-0094: a lease write is one data sync of the file in place: the
    /// file keeps its inode and size (no staging file, no rename, so no
    /// directory sync), and the other slot is left as it was.
    #[test]
    fn store_writes_its_slot_in_place() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("in-place");
        let state = dir.join("state");
        create_state(&state, &lease(1, "primary")).unwrap();
        let before = fs::metadata(&state).unwrap();
        let other = fs::read(&state).unwrap()[slot_of(1)..slot_of(1) + SLOT].to_vec();
        store(&state, &lease(2, "standby")).unwrap();
        let after = fs::metadata(&state).unwrap();
        assert_eq!((after.ino(), after.len()), (before.ino(), 2 * SLOT as u64));
        assert_eq!(
            fs::read(&state).unwrap()[slot_of(1)..slot_of(1) + SLOT],
            other[..]
        );
    }

    /// The lease write's cost on a real file system (TASK-0094): run with
    /// `BENNU_STORE_BENCH=<dir on that file system> cargo test -p bennu-rig
    /// --lib witness_store_cost -- --ignored --nocapture`. Prints each of
    /// 10 grants' fence -> granted time (a local agent that confirms at
    /// once), most of which is the sync.
    #[test]
    #[ignore]
    fn witness_store_cost() {
        let dir =
            PathBuf::from(std::env::var("BENNU_STORE_BENCH").expect("BENNU_STORE_BENCH=<dir>"));
        fs::create_dir_all(&dir).unwrap();
        let state = dir.join(format!("lease-{}", std::process::id()));
        let agent = TcpListener::bind("127.0.0.1:0").unwrap();
        let agent_at = agent.local_addr().unwrap();
        thread::spawn(move || {
            for c in agent.incoming() {
                let mut c = c.unwrap();
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let node = line.trim_end().strip_prefix("fence ").unwrap().to_string();
                c.write_all(format!("fenced {node}\n").as_bytes()).unwrap();
            }
        });
        let cfg = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            state: state.clone(),
            log: dir.join("log"),
            fence_agent: agent_at,
            init_holder: "a".into(),
            fence_timeout: Duration::from_secs(5),
            plant_grant_before_fence: false,
            holder_timeout: TIMEOUT,
            plant_grant_on_claim: false,
        };
        let mut l = load_or_init(&state, &lease(1, "a")).unwrap().0;
        let silent = Some(Duration::from_secs(1));
        let mut ms = Vec::new();
        for _ in 0..10 {
            let next = if l.holder == "a" { "b" } else { "a" };
            let mut fenced = None;
            let c = claim(l.term, next);
            let reply = answer(&cfg, &mut l, &c, silent, &mut |n: &str| {
                if n.starts_with("fenced ") {
                    fenced = Some(std::time::Instant::now());
                }
            });
            let t = fenced.expect("fenced").elapsed().as_secs_f64() * 1e3;
            assert_eq!(reply, format!("granted {}", l.term));
            ms.push(t);
        }
        // The last grant is what a restarted witness reads.
        assert_eq!(load_or_init(&state, &lease(1, "a")).unwrap().0, l);
        fs::remove_file(&state).unwrap();
        let mut sorted = ms.clone();
        sorted.sort_by(f64::total_cmp);
        println!(
            "fenced -> granted ms: {ms:.1?}; min {:.1} median {:.1} max {:.1}",
            sorted[0], sorted[4], sorted[9]
        );
    }

    #[test]
    fn wire_lines_parse() {
        let bare = Claim {
            uplink: None,
            ..claim(3, "standby")
        };
        assert_eq!(parse_claim("claim 3 standby\n").unwrap(), bare);
        assert_eq!(
            parse_claim("claim 3 standby uplink up\n").unwrap(),
            claim(3, "standby")
        );
        let down = parse_claim("claim 3 standby uplink down").unwrap();
        assert_eq!(down.uplink, Some(false));
        for c in [bare, claim(3, "standby"), down] {
            assert_eq!(
                parse_claim(&claim_line(c.term, &c.node, c.uplink)).unwrap(),
                c
            );
        }
        assert!(parse_claim("claim 3 standby uplink").is_err());
        assert!(parse_claim("claim 3 standby uplink maybe").is_err());
        assert!(parse_claim("claim standby 3").is_err());
        assert_eq!(parse_reply("granted 4\n").unwrap(), Reply::Granted(4));
        assert_eq!(
            parse_reply("refused fence-failed x\n").unwrap(),
            Reply::Refused(Refusal::parse("fence-failed x"))
        );
        assert!(parse_reply("ok").is_err());
        assert_eq!(
            parse_lease_reply("lease 3 primary\n").unwrap(),
            lease(3, "primary")
        );
        assert!(parse_lease_reply("lease 3").is_err());
        assert!(parse_lease_reply("granted 3").is_err());
        assert_eq!(
            parse_cut("cut primary primary-up primary-repl\n").unwrap(),
            (
                "primary".into(),
                vec!["primary-up".into(), "primary-repl".into()]
            )
        );
        assert_eq!(
            parse_cut("cut primary none").unwrap(),
            ("primary".into(), vec![])
        );
        assert!(parse_cut("cut primary").is_err());
    }

    /// The witness's IO on loopback with a stand-in fence agent: a grant
    /// only after the agent confirmed; an agent that never answers gives
    /// a refusal and leaves the lease (fail closed); a restarted witness
    /// keeps the granted lease.
    #[test]
    fn fails_closed_on_a_fence_timeout_and_persists_a_grant() {
        // Under target/: build output, so no cleanup is needed here.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("witness-{}-{}", std::process::id(), now_ns()));
        fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state");
        // A silent agent: accepts, never answers.
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let silent_at = silent.local_addr().unwrap();
        thread::spawn(move || {
            let _held: Vec<_> = silent.incoming().collect();
        });
        let cfg = |agent| Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            state: state.clone(),
            log: dir.join("log"),
            fence_agent: agent,
            init_holder: "primary".into(),
            fence_timeout: Duration::from_millis(200),
            plant_grant_before_fence: false,
            holder_timeout: TIMEOUT,
            plant_grant_on_claim: false,
        };
        let silent = Some(Duration::from_secs(1));
        let mut l = load_or_init(&state, &lease(1, "primary")).unwrap().0;
        let reply = answer(
            &cfg(silent_at),
            &mut l,
            &claim(1, "standby"),
            silent,
            &mut |_| (),
        );
        assert!(reply.starts_with("refused fence-failed primary"), "{reply}");
        assert_eq!(l, lease(1, "primary"));
        assert_eq!(load_or_init(&state, &lease(9, "x")).unwrap().0, l);
        // A confirming agent.
        let agent = TcpListener::bind("127.0.0.1:0").unwrap();
        let agent_at = agent.local_addr().unwrap();
        thread::spawn(move || {
            for c in agent.incoming() {
                let mut c = c.unwrap();
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let node = line.trim_end().strip_prefix("fence ").unwrap().to_string();
                c.write_all(format!("fenced {node}\n").as_bytes()).unwrap();
            }
        });
        let reply = answer(
            &cfg(agent_at),
            &mut l,
            &claim(1, "standby"),
            silent,
            &mut |_| (),
        );
        assert_eq!(reply, "granted 2");
        // Restart: the stored lease, not the initial one.
        let (restored, was) = load_or_init(&state, &lease(1, "primary")).unwrap();
        assert!(was);
        assert_eq!(restored, lease(2, "standby"));
        let mut r = restored;
        let again = answer(
            &cfg(agent_at),
            &mut r,
            &claim(1, "primary"),
            silent,
            &mut |_| (),
        );
        assert!(again.starts_with("refused stale-term"), "{again}");
        // The new holder goes sole (term 3, no fence asked: the silent
        // agent would refuse); a restarted witness keeps that lease and
        // refuses the old holder's claim of term 2.
        let sole = answer(
            &cfg(silent_at),
            &mut r,
            &claim(2, "standby"),
            None,
            &mut |_| (),
        );
        assert_eq!(sole, "granted 3");
        let (mut r, _) = load_or_init(&state, &lease(1, "primary")).unwrap();
        assert_eq!(r, lease(3, "standby"));
        let stale = answer(
            &cfg(agent_at),
            &mut r,
            &claim(2, "primary"),
            silent,
            &mut |_| (),
        );
        assert!(
            stale.starts_with("refused stale-term claim 2 primary"),
            "{stale}"
        );
    }
}
