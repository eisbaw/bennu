//! `bennu-harness`: command-line front end of the acceptance harness.
//! Thin IO shell over the library; see `acceptance/FORMATS.md`.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use bennu_harness::check::{Evidence, check, undelivered_after_kill};
use bennu_harness::client::{self, ClientConfig};
use bennu_harness::client_log::{ClientLog, EndReason};
use bennu_harness::gate;
use bennu_harness::guest_frames::GuestFrames;
use bennu_harness::ids;
use bennu_harness::manifest::Manifest;
use bennu_harness::query::{self, QueryOutcome, QueryResult};
use bennu_harness::rig_log::RigLog;
use bennu_harness::text::{self, ParseError};
use bennu_harness::verdict::{Code, Reason, Verdict};

const USAGE: &str = "\
usage:
  bennu-harness client --server ADDR --nonce HEX16 --count N --log PATH
                       [--interval-ms 10] [--payload-bytes 64]
                       [--reply-timeout-ms 10000] [--connect-timeout-ms 5000]
                       [--hold-after-ack N --hold-file PATH]
      exit 0 if every transaction was acknowledged, 1 otherwise; with a hold,
      after ack N send nothing until PATH exists (a rig sets up a quiet guest)
  bennu-harness query --server ADDR --node NAME --out PATH [--timeout-ms 5000]
      exit 0 if the node answered, 1 otherwise (PATH is written either way)
  bennu-harness ids --client-log PATH --query PATH
      exact comparison for a run without faults: the query lists exactly the
      client-acknowledged IDs of the run's nonce; exit 0 equal, 1 differs
      (one line per difference) or the query failed, 2 the evidence proves
      nothing (unreadable, inconsistent client log, client not ended done,
      no acks)
  bennu-harness check --client-log PATH --manifest PATH --rig-log PATH [--query PATH]
                      [--guest-frames PATH]
  bennu-harness check --run DIR
      prints the verdict; exit 0 PASS, 1 FAIL, 2 INVALID. --run judges a run
      directory: client.log, manifest, rig.log, query if present and
      guest-frames (rig log 3), named relative to DIR, so the verdict does
      not depend on where DIR lives; info lines go to stderr
  bennu-harness replay --run DIR
      re-judges DIR as check --run does and compares with DIR/verdict;
      exit 0 reproduced byte for byte, 1 differs (both printed)
  bennu-harness gate-check --run DIR
      judges an output-gate run: DIR/gate.log and DIR/frames; prints the gate
      verdict; exit 0 PASS, 1 FAIL, 2 INVALID
  bennu-harness nonce
      prints a fresh per-run nonce from /dev/urandom
Output files must not exist yet: evidence is never overwritten.
Exit 64: usage error. Exit 70: harness error (e.g. cannot write evidence).";

const EXIT_USAGE: u8 = 64;
const EXIT_HARNESS: u8 = 70;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        return usage("missing subcommand");
    };
    let result = match cmd.as_str() {
        "client" => cmd_client(rest),
        "query" => cmd_query(rest),
        "check" => cmd_check(rest),
        "replay" => cmd_replay(rest),
        "ids" => cmd_ids(rest),
        "gate-check" => cmd_gate_check(rest),
        "nonce" if rest.is_empty() => cmd_nonce(),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => return usage(&format!("unknown subcommand '{other}'")),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(CliError::Usage(m)) => usage(&m),
        Err(CliError::Harness(m)) => {
            eprintln!("bennu-harness {cmd}: error: {m}");
            ExitCode::from(EXIT_HARNESS)
        }
    }
}

enum CliError {
    Usage(String),
    Harness(String),
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("bennu-harness: {msg}\n{USAGE}");
    ExitCode::from(EXIT_USAGE)
}

/// `--key value` pairs; every key must be in `allowed`, at most once.
fn options(args: &[String], allowed: &[&str]) -> Result<HashMap<String, String>, CliError> {
    let mut out = HashMap::new();
    let mut it = args.iter();
    while let Some(k) = it.next() {
        let key = k
            .strip_prefix("--")
            .filter(|k| allowed.contains(k))
            .ok_or_else(|| CliError::Usage(format!("unexpected argument '{k}'")))?;
        let v = it
            .next()
            .ok_or_else(|| CliError::Usage(format!("--{key} needs a value")))?;
        if out.insert(key.to_string(), v.clone()).is_some() {
            return Err(CliError::Usage(format!("--{key} given twice")));
        }
    }
    Ok(out)
}

fn required<'a>(o: &'a HashMap<String, String>, key: &str) -> Result<&'a str, CliError> {
    o.get(key)
        .map(String::as_str)
        .ok_or_else(|| CliError::Usage(format!("missing --{key}")))
}

fn number(o: &HashMap<String, String>, key: &str, default: u64) -> Result<u64, CliError> {
    o.get(key).map_or(Ok(default), |v| {
        text::parse_u64(v).map_err(|e| CliError::Usage(format!("--{key}: {e}")))
    })
}

fn create_new(path: &str) -> Result<File, CliError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| CliError::Harness(format!("create {path}: {e}")))
}

fn cmd_client(args: &[String]) -> Result<u8, CliError> {
    let o = options(
        args,
        &[
            "server",
            "nonce",
            "count",
            "log",
            "interval-ms",
            "payload-bytes",
            "reply-timeout-ms",
            "connect-timeout-ms",
            "hold-after-ack",
            "hold-file",
        ],
    )?;
    let hold = match (o.get("hold-after-ack"), o.get("hold-file")) {
        (None, None) => None,
        (Some(n), Some(f)) => Some(client::Hold {
            after_ack: text::parse_u64(n)
                .map_err(|e| CliError::Usage(format!("--hold-after-ack: {e}")))?,
            release: f.into(),
        }),
        _ => {
            return Err(CliError::Usage(
                "--hold-after-ack and --hold-file go together".into(),
            ));
        }
    };
    let cfg = ClientConfig {
        server: required(&o, "server")?.to_string(),
        nonce: text::parse_nonce(required(&o, "nonce")?)
            .map_err(|e| CliError::Usage(format!("--nonce: {e}")))?,
        count: text::parse_u64(required(&o, "count")?)
            .map_err(|e| CliError::Usage(format!("--count: {e}")))?,
        interval: Duration::from_millis(number(&o, "interval-ms", 10)?),
        payload_bytes: usize::try_from(number(&o, "payload-bytes", 64)?)
            .map_err(|_| CliError::Usage("--payload-bytes too large".into()))?,
        reply_timeout: Duration::from_millis(number(&o, "reply-timeout-ms", 10_000)?),
        connect_timeout: Duration::from_millis(number(&o, "connect-timeout-ms", 5_000)?),
        hold,
    };
    if cfg.reply_timeout.is_zero() || cfg.connect_timeout.is_zero() {
        return Err(CliError::Usage("timeouts must be positive".into()));
    }
    // The checker must be able to read back every record in one RECORDS reply.
    if cfg.count > bennu_wire::MAX_RECORDS as u64 {
        return Err(CliError::Usage(format!(
            "--count {} exceeds {}, the most records one query reply carries",
            cfg.count,
            bennu_wire::MAX_RECORDS
        )));
    }
    let path = required(&o, "log")?;
    let mut log = create_new(path)?;
    let end = client::run(&cfg, &mut log)
        .map_err(|e| CliError::Harness(format!("writing {path}: {e}")))?;
    if end != EndReason::Done {
        eprintln!("bennu-harness client: ended '{}', see {path}", end.as_str());
    }
    Ok(u8::from(end != EndReason::Done))
}

fn cmd_query(args: &[String]) -> Result<u8, CliError> {
    let o = options(args, &["server", "node", "out", "timeout-ms"])?;
    let node = text::parse_name(required(&o, "node")?)
        .map_err(|e| CliError::Usage(format!("--node: {e}")))?;
    let timeout = Duration::from_millis(number(&o, "timeout-ms", 5_000)?);
    if timeout.is_zero() {
        return Err(CliError::Usage("--timeout-ms must be positive".into()));
    }
    let path = required(&o, "out")?;
    let mut out = create_new(path)?;
    let result = query::query(required(&o, "server")?, &node, timeout);
    out.write_all(result.render().as_bytes())
        .and_then(|()| out.sync_all())
        .map_err(|e| CliError::Harness(format!("writing {path}: {e}")))?;
    match &result.outcome {
        QueryOutcome::Records(_) => Ok(0),
        QueryOutcome::Error(e) => {
            eprintln!("bennu-harness query: {e}");
            Ok(1)
        }
    }
}

fn cmd_check(args: &[String]) -> Result<u8, CliError> {
    let verdict = if args.first().is_some_and(|a| a == "--run") {
        let o = options(args, &["run"])?;
        judge_run(run_dir(&o)?)
    } else {
        let o = options(
            args,
            &["client-log", "manifest", "rig-log", "query", "guest-frames"],
        )?;
        judge(
            Path::new(""),
            &EvidencePaths {
                client: required(&o, "client-log")?,
                manifest: required(&o, "manifest")?,
                rig: required(&o, "rig-log")?,
                query: o.get("query").map(String::as_str),
                frames: o.get("guest-frames").map(String::as_str),
            },
        )
    };
    print!("{}", verdict.render());
    Ok(verdict.kind().exit_code() as u8)
}

/// Re-judge a run directory and compare with the verdict recorded in it.
fn cmd_replay(args: &[String]) -> Result<u8, CliError> {
    let o = options(args, &["run"])?;
    let dir = run_dir(&o)?;
    let recorded_path = dir.join("verdict");
    let recorded = fs::read_to_string(&recorded_path)
        .map_err(|e| CliError::Harness(format!("{}: {e}", recorded_path.display())))?;
    let replayed = judge_run(dir).render();
    if replayed == recorded {
        print!("replay reproduced {}\n{replayed}", dir.display());
        Ok(0)
    } else {
        print!(
            "replay differs {}\n--- recorded\n{recorded}--- replayed\n{replayed}",
            dir.display()
        );
        Ok(1)
    }
}

/// Evidence file names, relative to the directory they are read from.
struct EvidencePaths<'a> {
    client: &'a str,
    manifest: &'a str,
    rig: &'a str,
    query: Option<&'a str>,
    /// Read only with a rig log 3, which needs it.
    frames: Option<&'a str>,
}

/// `--run DIR`: a directory, or a harness error naming it. A mistyped path
/// is the caller's mistake, not a run that proves nothing.
fn run_dir(o: &HashMap<String, String>) -> Result<&Path, CliError> {
    let dir = Path::new(required(o, "run")?);
    if !dir.is_dir() {
        return Err(CliError::Harness(format!(
            "--run {}: not a directory",
            dir.display()
        )));
    }
    Ok(dir)
}

/// The evidence files of a run directory. A run that promoted a node has a
/// query file and one that did not has none; whether a missing query is
/// missing evidence is the checker's call (`no-query-evidence`). A missing
/// `guest-frames` beside a rig log 3 is bad evidence.
fn judge_run(dir: &Path) -> Verdict {
    let query = dir.join("query").exists().then_some("query");
    judge(
        dir,
        &EvidencePaths {
            client: "client.log",
            manifest: "manifest",
            rig: "rig.log",
            query,
            frames: Some("guest-frames"),
        },
    )
}

/// Parse and check the evidence under `base`. Details name files as given
/// in `paths`, not joined with `base`, so a run directory gives the same
/// verdict wherever it lives. Frames a node sent after the kill that its
/// cut links dropped are printed to stderr, as information only.
fn judge(base: &Path, paths: &EvidencePaths) -> Verdict {
    match load_evidence(base, paths) {
        Ok((client, manifest, rig, query, frames)) => {
            let ev = Evidence {
                client: &client,
                manifest: &manifest,
                rig: &rig,
                query: query.as_ref(),
                frames: frames.as_ref(),
            };
            for (node, n) in undelivered_after_kill(&ev) {
                eprintln!("info undelivered-after-kill {node} {n}");
            }
            check(&ev)
        }
        // Unreadable or malformed evidence proves nothing about the system.
        Err(e) => Verdict::new(vec![Reason::new(Code::BadEvidence, e)], 0, 0, None),
    }
}

type Loaded = (
    ClientLog,
    Manifest,
    RigLog,
    Option<QueryResult>,
    Option<GuestFrames>,
);

fn load_evidence(base: &Path, paths: &EvidencePaths) -> Result<Loaded, String> {
    let read = |p: &str| fs::read_to_string(base.join(p)).map_err(|e| format!("{p}: {e}"));
    let pe = |e: ParseError| e.to_string();
    let client = ClientLog::parse(&read(paths.client)?, paths.client).map_err(pe)?;
    let manifest = Manifest::parse(&read(paths.manifest)?, paths.manifest).map_err(pe)?;
    let rig = RigLog::parse(&read(paths.rig)?, paths.rig).map_err(pe)?;
    let query = match paths.query {
        Some(p) => Some(QueryResult::parse(&read(p)?, p).map_err(pe)?),
        None => None,
    };
    // A rig log 2 carries its capture summaries; a 3 has guest frames.
    let frames = match (rig.version >= 3, paths.frames) {
        (false, _) => None,
        (true, Some(p)) => Some(GuestFrames::parse(&read(p)?, p).map_err(pe)?),
        (true, None) => return Err(format!("{}: a rig log 3 needs --guest-frames", paths.rig)),
    };
    Ok((client, manifest, rig, query, frames))
}

fn cmd_nonce() -> Result<u8, CliError> {
    let mut b = [0u8; 8];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| CliError::Harness(format!("/dev/urandom: {e}")))?;
    let mut out = io::stdout();
    writeln!(out, "{}", text::fmt_nonce(u64::from_be_bytes(b)))
        .map_err(|e| CliError::Harness(e.to_string()))?;
    Ok(0)
}

fn cmd_ids(args: &[String]) -> Result<u8, CliError> {
    const INVALID: u8 = 2;
    let o = options(args, &["client-log", "query"])?;
    let (cp, qp) = (required(&o, "client-log")?, required(&o, "query")?);
    let parsed = (|| -> Result<(ClientLog, QueryResult), String> {
        let read = |p: &str| fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
        let client = ClientLog::parse(&read(cp)?, cp).map_err(|e| e.to_string())?;
        let query = QueryResult::parse(&read(qp)?, qp).map_err(|e| e.to_string())?;
        Ok((client, query))
    })();
    let (client, query) = match parsed {
        Ok(p) => p,
        Err(e) => {
            println!("bad-evidence {e}");
            return Ok(INVALID);
        }
    };
    if let Some(v) = client.first_violation() {
        println!("client-log-inconsistent {v}");
        return Ok(INVALID);
    }
    // A run that did not end `done` had a fault; this check is for runs
    // without one, so it proves nothing there.
    match client.end() {
        Some((_, EndReason::Done, _)) => {}
        other => {
            let how = other.map_or("no end line".to_string(), |e| {
                format!("end {}", e.1.as_str())
            });
            println!("client-not-done the client log has {how}");
            return Ok(INVALID);
        }
    }
    // Zero acks would match an empty store: equal, and proves nothing.
    if client.acks().next().is_none() {
        println!("no-acks the client log acknowledges nothing");
        return Ok(INVALID);
    }
    let records = match &query.outcome {
        QueryOutcome::Records(rs) => rs,
        QueryOutcome::Error(e) => {
            println!("query-failed {e}");
            return Ok(1);
        }
    };
    let diffs = ids::compare(&client, records);
    for d in &diffs {
        println!("{}", d.line());
    }
    if diffs.is_empty() {
        println!(
            "ids-match {} {}",
            text::fmt_nonce(client.header.nonce),
            client.acks().count()
        );
        Ok(0)
    } else {
        Ok(1)
    }
}

/// Judge an output-gate run directory (`gate.log`, `frames`, and `acks`
/// if there is one). Unreadable or malformed evidence is INVALID
/// `bad-evidence`, naming the file.
fn cmd_gate_check(args: &[String]) -> Result<u8, CliError> {
    let o = options(args, &["run"])?;
    let dir = run_dir(&o)?;
    let read = |name: &str| fs::read_to_string(dir.join(name)).map_err(|e| format!("{name}: {e}"));
    let verdict = read("gate.log")
        .and_then(|t| gate::GateLog::parse(&t, "gate.log").map_err(|e| e.to_string()))
        .and_then(|log| {
            let f = read("frames")?;
            let frames = gate::Frames::parse(&f, "frames").map_err(|e| e.to_string())?;
            let acks = match fs::read_to_string(dir.join("acks")) {
                Ok(t) => Some(gate::Acks::parse(&t, "acks").map_err(|e| e.to_string())?),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("acks: {e}")),
            };
            Ok(gate::judge(&log, &frames, acks.as_ref()))
        })
        .unwrap_or_else(|e| gate::GateVerdict {
            reasons: vec![gate::Reason {
                code: gate::Code::BadEvidence,
                detail: e,
            }],
            ..gate::GateVerdict::default()
        });
    print!("{}", verdict.render());
    Ok(verdict.kind().exit_code())
}
