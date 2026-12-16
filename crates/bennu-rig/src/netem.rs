//! netem over rtnetlink (TASK-0153): the weather steps' `tc qdisc change
//! ... netem <args>` as netlink messages, so a step is one `send` per
//! namespace on a socket opened once, not a spawned `tc` (13-73 ms under
//! load). Pure: the argument parser and the message builder. The IO is
//! [`crate::netlink::Rtnl`].
//!
//! Only the arguments the weather cases use: `delay D [J]`, `loss P%`,
//! `loss gemodel p [r [1-h [1-k]]]`, `rate R`, `reorder P% [C%]`,
//! `duplicate P%`. An empty string clears the condition. Unlike `tc`,
//! a change always carries the rate (0: none), so a step that names no
//! rate never keeps an earlier one.
//!
//! `TCA_OPTIONS` of netem is `struct tc_netem_qopt` followed by netem's
//! own attributes (not a nested set), as `tc` builds it; the delays go as
//! `TCA_NETEM_LATENCY64`/`JITTER64` in ns, which the kernel takes over the
//! qopt's tick fields.

use crate::netlink::{NLM_F_ACK, NLM_F_REQUEST, RTM_NEWQDISC, TCA_KIND, TCA_OPTIONS};
use crate::netlink::{push_attr, qdisc_msg};

/// `<linux/pkt_sched.h>`.
const TCA_NETEM_REORDER: u16 = 3;
const TCA_NETEM_LOSS: u16 = 5;
const TCA_NETEM_RATE: u16 = 6;
const TCA_NETEM_RATE64: u16 = 8;
const TCA_NETEM_LATENCY64: u16 = 10;
const TCA_NETEM_JITTER64: u16 = 11;
const NETEM_LOSS_GE: u16 = 2;
/// `NLA_F_NESTED`.
const NLA_F_NESTED: u16 = 0x8000;

/// One netem configuration. Probabilities as the kernel takes them:
/// 0 is never, `u32::MAX` always.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Netem {
    pub latency_ns: u64,
    pub jitter_ns: u64,
    pub loss: u32,
    /// Gilbert-Elliott `(p, r, h, k1)` as the kernel takes them (`h` is
    /// the chance to pass in the bad state, `k1` to lose in the good one).
    pub gemodel: Option<[u32; 4]>,
    /// Bytes per second; 0: no rate.
    pub rate_bps: u64,
    pub reorder: Option<(u32, u32)>,
    pub duplicate: u32,
}

/// `p%` as the kernel's fraction of `u32::MAX` (`tc`'s `get_percent`).
fn percent(s: &str) -> Result<u32, String> {
    let v: f64 = s
        .strip_suffix('%')
        .ok_or_else(|| format!("netem: '{s}' is not a percentage"))?
        .parse()
        .map_err(|e| format!("netem: '{s}': {e}"))?;
    if !(0.0..=100.0).contains(&v) {
        return Err(format!("netem: '{s}' outside 0-100 %"));
    }
    Ok((v / 100.0 * f64::from(u32::MAX)).round() as u32)
}

/// A time as `tc` writes it (`2ms`, `500us`, `1s`), ns.
fn time_ns(s: &str) -> Result<u64, String> {
    let (num, unit) = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|i| s.split_at(i))
        .ok_or_else(|| format!("netem: '{s}' has no unit"))?;
    let scale = match unit {
        "s" => 1e9,
        "ms" => 1e6,
        "us" => 1e3,
        "ns" => 1.0,
        _ => return Err(format!("netem: '{s}': unknown time unit")),
    };
    let v: f64 = num.parse().map_err(|e| format!("netem: '{s}': {e}"))?;
    Ok((v * scale).round() as u64)
}

/// A rate as `tc` writes it (`10mbit`, `1gbit`, `100kbit`), bytes per
/// second.
fn rate_bps(s: &str) -> Result<u64, String> {
    let (num, unit) = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|i| s.split_at(i))
        .ok_or_else(|| format!("netem: '{s}' has no unit"))?;
    let bits = match unit {
        "bit" => 1.0,
        "kbit" => 1e3,
        "mbit" => 1e6,
        "gbit" => 1e9,
        _ => return Err(format!("netem: '{s}': unknown rate unit")),
    };
    let v: f64 = num.parse().map_err(|e| format!("netem: '{s}': {e}"))?;
    Ok((v * bits / 8.0).round() as u64)
}

/// Parse `tc`'s netem arguments (the subset above). Pure.
pub fn parse(args: &str) -> Result<Netem, String> {
    let w: Vec<&str> = args.split_whitespace().collect();
    let mut n = Netem::default();
    let mut i = 0;
    let is_pct = |j: usize| w.get(j).is_some_and(|s| s.ends_with('%'));
    let need = |j: usize| {
        w.get(j)
            .copied()
            .ok_or_else(|| format!("netem: '{}' needs a value", w[j - 1]))
    };
    while i < w.len() {
        match w[i] {
            "delay" => {
                n.latency_ns = time_ns(need(i + 1)?)?;
                i += 2;
                if let Some(j) = w
                    .get(i)
                    .filter(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                {
                    n.jitter_ns = time_ns(j)?;
                    i += 1;
                }
            }
            "loss" if w.get(i + 1) == Some(&"gemodel") => {
                // tc's defaults: r 100 %, 1-h 100 % (h 0), 1-k 0 %.
                let mut ge = [percent(need(i + 2)?)?, u32::MAX, 0, 0];
                i += 3;
                for (k, slot) in [1usize, 2, 3].into_iter().enumerate() {
                    if !is_pct(i) {
                        break;
                    }
                    let v = percent(w[i])?;
                    // "1-h" on the command line, h in the kernel.
                    ge[slot] = if k == 1 { u32::MAX - v } else { v };
                    i += 1;
                }
                n.gemodel = Some(ge);
            }
            "loss" => {
                n.loss = percent(need(i + 1)?)?;
                i += 2;
            }
            "rate" => {
                n.rate_bps = rate_bps(need(i + 1)?)?;
                i += 2;
            }
            "reorder" => {
                let p = percent(need(i + 1)?)?;
                i += 2;
                let c = if is_pct(i) {
                    i += 1;
                    percent(w[i - 1])?
                } else {
                    0
                };
                n.reorder = Some((p, c));
            }
            "duplicate" => {
                n.duplicate = percent(need(i + 1)?)?;
                i += 2;
            }
            other => return Err(format!("netem: unsupported argument '{other}' in '{args}'")),
        }
    }
    if n.reorder.is_some() && n.latency_ns == 0 {
        return Err(format!("netem: reorder needs a delay ('{args}')"));
    }
    Ok(n)
}

/// `tc qdisc change dev <ifindex> parent <parent> handle <handle> netem
/// ... limit <limit>`, with an ack. Pure.
pub fn change_msg(
    seq: u32,
    ifindex: u32,
    parent: u32,
    handle: u32,
    n: &Netem,
    limit: u32,
) -> Vec<u8> {
    let le = |v: u32| v.to_ne_bytes();
    // struct tc_netem_qopt { latency, limit, loss, gap, duplicate, jitter }
    let mut opt = Vec::with_capacity(24 + 96);
    // gap 1 with a reorder, as tc sets it.
    let gap = u32::from(n.reorder.is_some());
    for v in [0, limit, n.loss, gap, n.duplicate, 0] {
        opt.extend_from_slice(&le(v));
    }
    if let Some((p, c)) = n.reorder {
        let mut r = le(p).to_vec();
        r.extend_from_slice(&le(c));
        push_attr(&mut opt, TCA_NETEM_REORDER, &r);
    }
    if let Some(ge) = n.gemodel {
        let mut g = Vec::new();
        for v in ge {
            g.extend_from_slice(&le(v));
        }
        let mut nested = Vec::new();
        push_attr(&mut nested, NETEM_LOSS_GE, &g);
        push_attr(&mut opt, TCA_NETEM_LOSS | NLA_F_NESTED, &nested);
    }
    // struct tc_netem_rate { rate, packet_overhead, cell_size, cell_overhead }
    let mut rate = le(u32::try_from(n.rate_bps).unwrap_or(u32::MAX)).to_vec();
    rate.extend_from_slice(&[0; 12]);
    push_attr(&mut opt, TCA_NETEM_RATE, &rate);
    if n.rate_bps > u64::from(u32::MAX) {
        push_attr(&mut opt, TCA_NETEM_RATE64, &n.rate_bps.to_ne_bytes());
    }
    push_attr(&mut opt, TCA_NETEM_LATENCY64, &n.latency_ns.to_ne_bytes());
    push_attr(&mut opt, TCA_NETEM_JITTER64, &n.jitter_ns.to_ne_bytes());
    let mut attrs = Vec::new();
    push_attr(&mut attrs, TCA_KIND, b"netem\0");
    push_attr(&mut attrs, TCA_OPTIONS, &opt);
    qdisc_msg(
        RTM_NEWQDISC,
        NLM_F_REQUEST | NLM_F_ACK,
        seq,
        ifindex,
        parent,
        handle,
        &attrs,
    )
}

/// A `tc` handle `major:minor`; `tc` reads both in hex (`20:` is 0x20).
pub const fn handle(major: u16, minor: u16) -> u32 {
    ((major as u32) << 16) | minor as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = u32::MAX;

    #[test]
    fn parses_every_weather_argument() {
        assert_eq!(parse("").unwrap(), Netem::default());
        assert_eq!(parse("loss 100%").unwrap().loss, ALL);
        assert_eq!(parse("loss 0.1%").unwrap().loss, 4_294_967);
        let j = parse("delay 2ms 2ms").unwrap();
        assert_eq!((j.latency_ns, j.jitter_ns), (2_000_000, 2_000_000));
        assert_eq!(parse("rate 10mbit").unwrap().rate_bps, 1_250_000);
        assert_eq!(parse("rate 10000mbit").unwrap().rate_bps, 1_250_000_000);
        let w = parse("delay 25ms loss 1%").unwrap();
        assert_eq!(
            (w.latency_ns, w.jitter_ns, w.loss),
            (25_000_000, 0, 42_949_673)
        );
        let r = parse("delay 1ms reorder 25% 50% duplicate 1%").unwrap();
        assert_eq!(r.reorder, Some((1_073_741_824, 2_147_483_648)));
        assert_eq!(r.duplicate, 42_949_673);
        // 1 % in, 30 % out, everything lost in the bad state, nothing in
        // the good one.
        let g = parse("loss gemodel 1% 30% 100% 0%").unwrap();
        assert_eq!(g.gemodel, Some([42_949_673, 1_288_490_189, 0, 0]));
        assert_eq!(g.loss, 0);
        assert_eq!(
            parse("loss gemodel 2%").unwrap().gemodel,
            Some([85_899_346, ALL, 0, 0])
        );
    }

    #[test]
    fn refuses_what_it_does_not_model() {
        for bad in [
            "corrupt 1%",
            "loss",
            "loss 1",
            "loss 101%",
            "delay 2",
            "rate 10",
            "reorder 25%",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_message_carries_the_band_and_every_option() {
        let n = parse("delay 1ms reorder 25% 50% loss gemodel 1% 30% 100% 0% rate 10mbit").unwrap();
        let m = change_msg(7, 3, handle(1, 2), handle(0x20, 0), &n, 100_000);
        assert_eq!(
            u32::from_ne_bytes(m[0..4].try_into().unwrap()) as usize,
            m.len()
        );
        // tcmsg: ifindex, handle 20: (hex, as tc reads it), parent 1:2.
        let u = |i: usize| u32::from_ne_bytes(m[i..i + 4].try_into().unwrap());
        assert_eq!(
            (u(16 + 4), u(16 + 8), u(16 + 12)),
            (3, 0x0020_0000, 0x0001_0002)
        );
        // TCA_KIND "netem", then TCA_OPTIONS: the qopt first.
        assert_eq!(&m[36 + 4..36 + 10], b"netem\0");
        let opt = 36 + 12 + 4;
        assert_eq!(u(opt + 4), 100_000, "limit");
        assert_eq!(u(opt + 12), 1, "gap with a reorder");
        // Every option present once, in tc's order.
        let tail = &m[opt + 24..];
        let mut kinds = Vec::new();
        let mut i = 0;
        while i < tail.len() {
            let len = u16::from_ne_bytes(tail[i..i + 2].try_into().unwrap()) as usize;
            kinds.push(u16::from_ne_bytes(tail[i + 2..i + 4].try_into().unwrap()));
            i += (len + 3) & !3;
        }
        assert_eq!(
            kinds,
            [
                TCA_NETEM_REORDER,
                TCA_NETEM_LOSS | NLA_F_NESTED,
                TCA_NETEM_RATE,
                TCA_NETEM_LATENCY64,
                TCA_NETEM_JITTER64
            ]
        );
        // A clear step still names rate 0 and no delay.
        let c = change_msg(1, 3, handle(1, 1), handle(0x10, 0), &Netem::default(), 5);
        assert_eq!(c.len(), 36 + 12 + 4 + 24 + 20 + 12 + 12);
    }
}

/// Against the kernel and `tc`: run inside a throwaway network namespace
/// (`just netlink-check` makes one). Each weather argument set, applied
/// once by `tc` and once by [`crate::netlink::Rtnl::netem`], must read
/// back the same in `tc qdisc show`.
#[cfg(test)]
mod live {
    use super::*;
    use std::process::Command;

    fn tc(args: &str) -> String {
        let o = Command::new("tc")
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "tc {args}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    #[test]
    #[ignore = "needs a network namespace of its own (just netlink-check)"]
    fn netlink_changes_read_back_as_tc_changes() {
        let _ = Command::new("ip")
            .args("link add dev nt type dummy".split(' '))
            .status();
        tc(
            "qdisc replace dev nt root handle 1: prio bands 2 priomap 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1",
        );
        tc("qdisc replace dev nt parent 1:1 handle 10: netem");
        tc("qdisc replace dev nt parent 1:2 handle 20: netem");
        let mut nl = crate::netlink::Rtnl::open("nt").unwrap();
        for args in [
            "loss 100%",
            "",
            "rate 10mbit",
            "rate 10000mbit",
            "delay 2ms 2ms",
            "loss 0.1%",
            "loss gemodel 1% 30% 100% 0%",
            "delay 1ms reorder 25% 50% duplicate 1%",
            "delay 25ms loss 1%",
            "",
        ] {
            // A fresh qdisc: `tc qdisc change` (and `replace` of a netem)
            // keeps an earlier rate when the arguments name none.
            tc("qdisc del dev nt parent 1:2 handle 20:");
            tc(&format!(
                "qdisc add dev nt parent 1:2 handle 20: netem {args} limit 1000"
            ));
            let by_tc = tc("qdisc show dev nt");
            // From a different state, so a field the message forgot shows.
            tc(
                "qdisc change dev nt parent 1:2 handle 20: netem delay 7ms loss 3% rate 1mbit limit 9",
            );
            let n = parse(args).unwrap();
            nl.netem(&[(handle(1, 2), handle(0x20, 0), n)], 1000)
                .unwrap_or_else(|e| panic!("netem {args}: {e}"));
            let by_nl = tc("qdisc show dev nt");
            assert_eq!(by_nl, by_tc, "netem {args}");
        }
    }
}
