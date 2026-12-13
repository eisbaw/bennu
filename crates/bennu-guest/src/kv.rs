//! `bennu_kv=OPS:MS`: a small key-value store under a skewed write load,
//! closer to a real service than the RAM writer, which rewrites whole
//! pages while changing one byte of each.
//!
//! Every MS milliseconds the thread does OPS puts. A put picks a key by a
//! Zipf law (exponent [`ZIPF_S`] over [`KEYS`] keys: a few keys take most
//! writes), overwrites that key's value slot with a fresh pseudo-random
//! value of [`VALUE_MIN`]..=[`VALUE_MAX`] bytes, bumps the key's index
//! entry (version, length) and appends a record to a circular log. Keys
//! map to slots through a fixed permutation, as a hash table would spread
//! them, so hot keys do not share pages by rank.
//!
//! Layout in guest RAM (about 10 MiB): values `KEYS * SLOT` bytes, index
//! `KEYS * 16` bytes, log [`LOG_BYTES`] bytes of [`LOG_RECORD`]-byte
//! records. The pacing is fixed (sleep after each batch), so time the
//! guest loses to pauses shows as fewer puts per second.

use std::time::{Duration, Instant};

/// Keys in the store; a power of two (the slot permutation needs it).
pub const KEYS: usize = 32_768;
/// Bytes of one value slot.
pub const SLOT: usize = 256;
pub const VALUE_MIN: usize = 32;
pub const VALUE_MAX: usize = 256;
/// Zipf exponent: about the skew of web caches and key-value traces.
pub const ZIPF_S: f64 = 0.99;
pub const LOG_BYTES: usize = 2 << 20;
pub const LOG_RECORD: usize = 32;
/// Multiplier of the key -> slot permutation (odd, so a bijection mod KEYS).
const SPREAD: usize = 40_503;

const _: () = assert!(KEYS.is_power_of_two() && SPREAD % 2 == 1);
const _: () = assert!(VALUE_MAX <= SLOT && VALUE_MIN <= VALUE_MAX);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kv {
    pub ops: usize,
    pub ms: u64,
}

/// Parse `OPS:MS`, both > 0. Pure.
pub fn parse(s: &str) -> Option<Kv> {
    let (ops, ms) = s.split_once(':')?;
    let (ops, ms): (usize, u64) = (ops.parse().ok()?, ms.parse().ok()?);
    (ops > 0 && ms > 0).then_some(Kv { ops, ms })
}

/// xorshift64*: deterministic, no dependency, good enough for a load.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Cumulative Zipf weights of ranks 0..n, normalised to end at 1. Pure.
pub fn zipf_cdf(n: usize, s: f64) -> Vec<f64> {
    let mut acc = 0.0;
    let mut cdf: Vec<f64> = (1..=n)
        .map(|k| {
            acc += 1.0 / (k as f64).powf(s);
            acc
        })
        .collect();
    for c in &mut cdf {
        *c /= acc;
    }
    cdf
}

/// The rank whose CDF interval holds `u` in [0, 1). Pure.
pub fn rank(cdf: &[f64], u: f64) -> usize {
    cdf.partition_point(|&c| c <= u).min(cdf.len() - 1)
}

/// Slot of a key rank: a fixed permutation of 0..KEYS. Pure.
pub fn slot(rank: usize) -> usize {
    rank.wrapping_mul(SPREAD) % KEYS
}

/// The store's memory.
pub struct Store {
    values: Vec<u8>,
    index: Vec<u64>,
    log: Vec<u8>,
    log_at: usize,
}

impl Store {
    pub fn new() -> Store {
        Store {
            values: vec![0; KEYS * SLOT],
            index: vec![0; KEYS * 2],
            log: vec![0; LOG_BYTES],
            log_at: 0,
        }
    }

    /// Put a fresh value of `len` bytes from `rng` under key rank `k`.
    pub fn put(&mut self, k: usize, len: usize, rng: &mut Rng, t: u64) {
        let s = slot(k);
        let v = &mut self.values[s * SLOT..s * SLOT + len];
        for chunk in v.chunks_mut(8) {
            let r = rng.next().to_le_bytes();
            chunk.copy_from_slice(&r[..chunk.len()]);
        }
        let version = self.index[s * 2] + 1;
        self.index[s * 2] = version;
        self.index[s * 2 + 1] = len as u64;
        let rec = &mut self.log[self.log_at..self.log_at + LOG_RECORD];
        rec[0..8].copy_from_slice(&(k as u64).to_le_bytes());
        rec[8..16].copy_from_slice(&version.to_le_bytes());
        rec[16..24].copy_from_slice(&(len as u64).to_le_bytes());
        rec[24..32].copy_from_slice(&t.to_le_bytes());
        self.log_at = (self.log_at + LOG_RECORD) % LOG_BYTES;
    }
}

/// Run the load forever; every second (guest clock) print the puts done
/// so far: `bennu-guest: work kv <puts> <ms since start>`.
pub fn run(kv: Kv) {
    let cdf = zipf_cdf(KEYS, ZIPF_S);
    let mut store = Store::new();
    let mut rng = Rng::new(0x6b76);
    let start = Instant::now();
    let (mut puts, mut next_report) = (0u64, Duration::from_secs(1));
    loop {
        let t = start.elapsed();
        for _ in 0..kv.ops {
            let k = rank(&cdf, rng.unit());
            let len = VALUE_MIN + (rng.next() as usize) % (VALUE_MAX - VALUE_MIN + 1);
            store.put(k, len, &mut rng, t.as_nanos() as u64);
            puts += 1;
        }
        // Keep the stores: the optimiser sees no reader otherwise.
        std::hint::black_box(&store);
        if t >= next_report {
            crate::report_work("kv", puts, t);
            next_report = t + Duration::from_secs(1);
        }
        std::thread::sleep(Duration::from_millis(kv.ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(parse("20:10"), Some(Kv { ops: 20, ms: 10 }));
        for bad in ["20", "0:10", "20:0", "x:1", "1:x", ""] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn zipf_is_skewed_and_covers_every_rank() {
        let cdf = zipf_cdf(KEYS, ZIPF_S);
        assert!((cdf[KEYS - 1] - 1.0).abs() < 1e-9);
        assert_eq!(rank(&cdf, 0.0), 0);
        assert_eq!(rank(&cdf, 0.999_999_999), KEYS - 1);
        // The top 1% of keys take far more than 1% of the puts.
        let top = cdf[KEYS / 100];
        assert!(top > 0.4, "top 1% weight {top}");
    }

    #[test]
    fn slot_is_a_permutation() {
        let mut seen = vec![false; KEYS];
        for k in 0..KEYS {
            assert!(!std::mem::replace(&mut seen[slot(k)], true), "{k}");
        }
        // Neighbouring ranks land on different pages.
        assert_ne!(slot(0) * SLOT / 4096, slot(1) * SLOT / 4096);
    }

    #[test]
    fn put_writes_value_index_and_log() {
        let mut s = Store::new();
        let mut r = Rng::new(1);
        s.put(3, 40, &mut r, 7);
        let at = slot(3);
        assert!(s.values[at * SLOT..at * SLOT + 40].iter().any(|&b| b != 0));
        assert!(
            s.values[at * SLOT + 40..(at + 1) * SLOT]
                .iter()
                .all(|&b| b == 0)
        );
        assert_eq!((s.index[at * 2], s.index[at * 2 + 1]), (1, 40));
        assert_eq!(&s.log[0..8], &3u64.to_le_bytes());
        assert_eq!(s.log_at, LOG_RECORD);
    }
}
