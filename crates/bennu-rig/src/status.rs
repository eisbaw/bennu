//! The operator's view of a node (TASK-0142): `bennu status`.
//!
//! The node's status file (`status` in its config; the supervisor writes
//! it as primary, the node as standby) is a few `<key> <value>` lines,
//! replaced whole: `role`, `term`, and for a primary `phase
//! seeding|protected|unprotected`, `protected yes|no`, `acked <E> <ns>`
//! (the newest epoch the standby acknowledged and when; written at a
//! phase change and at most once a second on acks) and, after a failed
//! self-check, `degraded <why>`. [`render`] prints it with the ack's age
//! and says whether the node is healthy: exit 0 for a standby or a
//! protected primary that is not degraded, 1 otherwise. Pure; the command
//! only reads the file.

use std::collections::BTreeMap;

/// The status file's lines by key (the first word); repeats and lines
/// without a value are refused, naming them. Pure.
pub fn parse(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut m = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (k, v) = line
            .split_once(' ')
            .ok_or_else(|| format!("status: '{line}': want <key> <value>"))?;
        if m.insert(k.to_string(), v.to_string()).is_some() {
            return Err(format!("status: '{k}' given twice"));
        }
    }
    if !m.contains_key("role") {
        return Err("status: no 'role' line".into());
    }
    Ok(m)
}

/// The phase a status file says (`None` for a standby's).
pub fn phase(text: &str) -> Option<String> {
    parse(text).ok()?.get("phase").cloned()
}

/// The newest acked epoch a status file says.
pub fn acked(text: &str) -> Option<u64> {
    parse(text)
        .ok()?
        .get("acked")?
        .split(' ')
        .next()?
        .parse()
        .ok()
}

/// Whether a status file says: primary of `term`, protected, not
/// degraded (whatever else it says, such as `acked`). Pure.
pub fn protected_primary(text: &str, term: u64) -> bool {
    parse(text).is_ok_and(|m| {
        m.get("role").map(String::as_str) == Some("primary")
            && m.get("term") == Some(&term.to_string())
            && m.get("phase").map(String::as_str) == Some("protected")
            && m.get("protected").map(String::as_str) == Some("yes")
            && !m.contains_key("degraded")
    })
}

/// What `bennu status` prints for `text` read at `now_ns`, and whether
/// the node is healthy (see the module doc). Pure.
pub fn render(text: &str, now_ns: u64) -> Result<(String, bool), String> {
    let m = parse(text)?;
    let mut out = String::new();
    for (k, v) in &m {
        out.push_str(&format!("{k} {v}\n"));
    }
    if let Some(t) = m
        .get("acked")
        .and_then(|a| a.split(' ').nth(1))
        .and_then(|t| t.parse::<u64>().ok())
    {
        out.push_str(&format!(
            "ack-age-ms {}\n",
            now_ns.saturating_sub(t) / 1_000_000
        ));
    }
    let healthy = match m["role"].as_str() {
        "standby" => true,
        "primary" => {
            m.get("protected").map(String::as_str) == Some("yes") && !m.contains_key("degraded")
        }
        r => return Err(format!("status: role '{r}'")),
    };
    out.push_str(if healthy {
        "healthy yes\n"
    } else {
        "healthy no\n"
    });
    Ok((out, healthy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_protected_primary_and_a_standby_are_healthy() {
        let p = "role primary\nterm 2\nphase protected\nprotected yes\nacked 41 1000000000\n";
        let (out, ok) = render(p, 1_250_000_000).unwrap();
        assert!(ok);
        assert!(
            out.contains("ack-age-ms 250\n") && out.ends_with("healthy yes\n"),
            "{out}"
        );
        assert_eq!(acked(p), Some(41));
        assert_eq!(phase(p).as_deref(), Some("protected"));
        assert!(render("role standby\nterm 2\n", 0).unwrap().1);
        assert!(protected_primary(p, 2) && !protected_primary(p, 3));
    }

    #[test]
    fn unprotected_seeding_or_degraded_is_not_healthy() {
        for p in [
            "role primary\nterm 3\nphase unprotected\nprotected no\n",
            "role primary\nterm 3\nphase seeding\nprotected no\n",
            "role primary\nterm 3\nphase protected\nprotected yes\ndegraded stalled epoch 9\n",
        ] {
            assert!(!render(p, 0).unwrap().1, "{p}");
        }
    }

    #[test]
    fn a_damaged_file_is_refused_by_name() {
        assert!(render("", 0).unwrap_err().contains("no 'role'"));
        assert!(
            render("role primary\nrole standby\n", 0)
                .unwrap_err()
                .contains("twice")
        );
        assert!(
            render("role\n", 0)
                .unwrap_err()
                .contains("want <key> <value>")
        );
        assert!(
            render("role leader\n", 0)
                .unwrap_err()
                .contains("role 'leader'")
        );
    }
}
