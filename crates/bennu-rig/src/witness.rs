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
//! state file (staged, fsynced, renamed) before the grant is answered, so
//! a restarted witness never grants the same term twice. Claims are
//! served one at a time, so two claims never race.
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
//! - witness: `claim <T> <node>` -> `granted <T'>` | `refused <reason>`;
//! - fence agent: `fence <node>` -> `fenced <node>` | `error <text>`.
//!
//! Unauthenticated, like the heartbeats (a rig stand-in, not a protocol
//! for a hostile network).

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use bennu_harness::text::now_ns;

use crate::rig::Result;
use crate::topology as topo;

/// Port of the witness on its witness-segment address.
pub const WITNESS_PORT: u16 = 4450;
/// Port of the fence agent on the switch's witness-segment address.
pub const FENCE_AGENT_PORT: u16 = 4451;
/// How long the witness waits for the fence agent's confirmation before
/// it refuses the claim. On the rig a fence is one spawned `tc`, which
/// took up to 140 ms on a loaded host.
pub const FENCE_TIMEOUT: Duration = Duration::from_millis(2000);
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
    Refuse(String),
}

/// The witness's answer to `claim <claim_term> <node>` under `lease`. Pure.
pub fn decide(lease: &Lease, claim_term: u64, node: &str) -> Decision {
    if claim_term == lease.term && node != lease.holder {
        return Decision::FenceThenGrant {
            holder: lease.holder.clone(),
            term: lease.term + 1,
        };
    }
    if claim_term + 1 == lease.term && node == lease.holder {
        return Decision::Regrant(lease.term);
    }
    Decision::Refuse(format!(
        "stale-term claim {claim_term} {node}, lease term {} holder {}",
        lease.term, lease.holder
    ))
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
pub fn parse_claim(line: &str) -> Result<(u64, String)> {
    match line.trim_end().split(' ').collect::<Vec<_>>()[..] {
        ["claim", t, node] => Ok((
            t.parse().map_err(|e| format!("claim term '{t}': {e}"))?,
            bennu_harness::text::parse_name(node)?,
        )),
        _ => Err(format!("not a claim: '{}'", line.trim_end())),
    }
}

/// The witness's reply to a claim, as the claimant reads it. Pure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Granted(u64),
    Refused(String),
}

pub fn parse_reply(line: &str) -> Result<Reply> {
    let line = line.trim_end();
    if let Some(t) = line.strip_prefix("granted ") {
        return Ok(Reply::Granted(
            t.parse().map_err(|e| format!("granted term '{t}': {e}"))?,
        ));
    }
    line.strip_prefix("refused ")
        .map(|r| Reply::Refused(r.to_string()))
        .ok_or_else(|| format!("not a witness reply: '{line}'"))
}

// ---- witness IO -----------------------------------------------------------

/// Witness options (`bennu-rig witness`).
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
}

/// The lease from `path`, or, if there is none, `init` written there.
/// Returns the lease and whether it was restored.
fn load_or_init(path: &Path, init: &Lease) -> Result<(Lease, bool)> {
    match fs::read_to_string(path) {
        Ok(text) => Ok((Lease::parse(&text)?, true)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            store(path, init)?;
            Ok((init.clone(), false))
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write `lease` to `path` whole: stage, fsync, rename, fsync the directory.
fn store(path: &Path, lease: &Lease) -> Result<()> {
    let staging = path.with_extension("staging");
    let mut f = File::create(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    f.write_all(lease.render().as_bytes())
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("{}: {e}", staging.display()))?;
    fs::rename(&staging, path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| format!("{}: fsync: {e}", dir.display()))
}

/// Serve claims one at a time, forever. Prints `listening <addr> term <T>
/// holder <h> restored|new` on stdout once bound.
pub fn run(cfg: &Config) -> Result<()> {
    let init = Lease {
        term: 1,
        holder: cfg.init_holder.clone(),
    };
    let (mut lease, restored) = load_or_init(&cfg.state, &init)?;
    let mut log = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&cfg.log)
        .map_err(|e| format!("{}: {e}", cfg.log.display()))?;
    let mut note = |line: &str| {
        // One write per line: a restarted witness appends to the same log.
        if let Err(e) = log.write_all(format!("{} {line}\n", now_ns()).as_bytes()) {
            eprintln!("bennu-rig witness: {}: {e}", cfg.log.display());
        }
    };
    let listener =
        TcpListener::bind(cfg.listen).map_err(|e| format!("bind {}: {e}", cfg.listen))?;
    let how = if restored { "restored" } else { "new" };
    note(&format!(
        "start term {} holder {} {how}",
        lease.term, lease.holder
    ));
    println!(
        "listening {} term {} holder {} {how}",
        cfg.listen, lease.term, lease.holder
    );
    io::stdout().flush().map_err(|e| e.to_string())?;
    for conn in listener.incoming() {
        let mut conn = match conn {
            Ok(c) => c,
            Err(e) => {
                note(&format!("accept-error {e}"));
                continue;
            }
        };
        let peer = conn
            .peer_addr()
            .map_or_else(|_| "?".to_string(), |a| a.to_string());
        let mut line = String::new();
        let read = conn
            .set_read_timeout(Some(Duration::from_secs(1)))
            .and_then(|()| BufReader::new(&conn).read_line(&mut line));
        if let Err(e) = read {
            note(&format!("read-error {peer} {e}"));
            continue;
        }
        let reply = match parse_claim(&line) {
            Err(e) => format!("refused bad-request {e}"),
            Ok((t, node)) => {
                note(&format!("claim {t} {node} from {peer}"));
                answer(cfg, &mut lease, t, &node, &mut note)
            }
        };
        note(&format!("reply {reply}"));
        if let Err(e) = conn.write_all(format!("{reply}\n").as_bytes()) {
            note(&format!("write-error {peer} {e}"));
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
    t: u64,
    node: &str,
    note: &mut impl FnMut(&str),
) -> String {
    match decide(lease, t, node) {
        Decision::Refuse(why) => format!("refused {why}"),
        Decision::Regrant(term) => format!("granted {term}"),
        Decision::FenceThenGrant { holder, term } => {
            let next = Lease {
                term,
                holder: node.to_string(),
            };
            if cfg.plant_grant_before_fence {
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

/// A standby's claim of the term after `term`.
pub fn claim(witness: SocketAddr, term: u64, node: &str, timeout: Duration) -> Result<Reply> {
    parse_reply(&request(witness, &format!("claim {term} {node}"), timeout)?)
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

    #[test]
    fn grants_the_next_term_only_to_a_claim_carrying_the_current_one() {
        let l = lease(1, "primary");
        assert_eq!(
            decide(&l, 1, "standby"),
            Decision::FenceThenGrant {
                holder: "primary".into(),
                term: 2
            }
        );
        // An older or a future term, or the holder claiming its own term.
        for (t, n) in [(0, "standby"), (2, "standby"), (1, "primary")] {
            assert!(matches!(decide(&l, t, n), Decision::Refuse(_)), "{t} {n}");
        }
    }

    #[test]
    fn a_granted_term_is_never_granted_to_another_node() {
        // After granting 2 to the standby: its retry gets the same grant,
        // anyone else claiming 1 (the old primary) is refused.
        let l = lease(2, "standby");
        assert_eq!(decide(&l, 1, "standby"), Decision::Regrant(2));
        assert!(matches!(decide(&l, 1, "primary"), Decision::Refuse(_)));
        assert!(matches!(decide(&l, 1, "other"), Decision::Refuse(_)));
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

    #[test]
    fn wire_lines_parse() {
        assert_eq!(
            parse_claim("claim 3 standby\n").unwrap(),
            (3, "standby".into())
        );
        assert!(parse_claim("claim standby 3").is_err());
        assert_eq!(parse_reply("granted 4\n").unwrap(), Reply::Granted(4));
        assert_eq!(
            parse_reply("refused fence-failed x\n").unwrap(),
            Reply::Refused("fence-failed x".into())
        );
        assert!(parse_reply("ok").is_err());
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
        };
        let mut l = load_or_init(&state, &lease(1, "primary")).unwrap().0;
        let reply = answer(&cfg(silent_at), &mut l, 1, "standby", &mut |_| ());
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
        let reply = answer(&cfg(agent_at), &mut l, 1, "standby", &mut |_| ());
        assert_eq!(reply, "granted 2");
        // Restart: the stored lease, not the initial one.
        let (restored, was) = load_or_init(&state, &lease(1, "primary")).unwrap();
        assert!(was);
        assert_eq!(restored, lease(2, "standby"));
        let mut r = restored;
        let again = answer(&cfg(agent_at), &mut r, 1, "primary", &mut |_| ());
        assert!(again.starts_with("refused stale-term"), "{again}");
    }
}
