//! Event triggers read from the growing client log (acceptance/FORMATS.md
//! "Client log"): faults fire on the client's n-th ack line, never on a
//! wall-clock time. Pure; the IO layer polls the file and calls [`scan`].

/// What the complete lines of a growing client log say so far.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    /// Sequence numbers of the ack lines, in order.
    pub acks: Vec<u64>,
    /// The `end` line's reason, if the client has finished.
    pub end: Option<String>,
}

/// Scan the complete lines (ending in `\n`) of a client log. A trailing
/// partial line is ignored: the client is still writing it. The header
/// lines are skipped; full validation is the checker's job.
pub fn scan(text: &str) -> Progress {
    let complete = match text.rfind('\n') {
        Some(i) => &text[..=i],
        None => "",
    };
    let mut p = Progress::default();
    for line in complete.lines() {
        let mut f = line.split(' ');
        let (Some(_t), Some(kind)) = (f.next(), f.next()) else {
            continue;
        };
        match kind {
            "ack" => {
                if let Some(seq) = f.next().and_then(|s| s.parse().ok()) {
                    p.acks.push(seq);
                }
            }
            "end" => p.end = f.next().map(str::to_string),
            _ => {}
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "remus-client-log 2\nclock realtime\nnonce 00000000c0ffee01\nserver 10.0.0.100:7000\ncount 2\npayload-bytes 64\ninterval-ns 10000000\nreply-timeout-ns 1500000000\n1 connect\n";

    #[test]
    fn counts_complete_ack_lines_only() {
        let log = format!("{HEAD}2 send 1 aa\n3 ack 1 aa\n4 send 2 bb\n5 ack 2 b");
        assert_eq!(scan(&log).acks, [1]);
        assert_eq!(scan(&format!("{log}b\n")).acks, [1, 2]);
        assert_eq!(scan(""), Progress::default());
        assert_eq!(scan("remus-client-log 2"), Progress::default());
    }

    #[test]
    fn reports_the_end_reason() {
        let log = format!("{HEAD}2 send 1 aa\n9 end timeout\n");
        assert_eq!(scan(&log).end.as_deref(), Some("timeout"));
        let log = format!("{HEAD}9 end protocol bad ack\n");
        assert_eq!(scan(&log).end.as_deref(), Some("protocol"));
        assert_eq!(scan(&format!("{HEAD}9 end time")).end, None);
    }
}
