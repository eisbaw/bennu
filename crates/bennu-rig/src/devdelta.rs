//! Device-state delta (pure): the device state of a cut against the one
//! the standby already holds (its parent's). Most of the blob is the same
//! at every cut, so the XOR of the two is mostly zero runs.
//!
//! Encoding, all integers u32 LE, repeated until it covers the base:
//!
//! ```text
//! <zeros> <n> <n bytes>   skip `zeros` unchanged bytes, then XOR the next
//!                         n bytes of the base with these
//! ```
//!
//! Only for blobs of the base's length; a blob of another length ships
//! raw. The batch header carries the CRC-32C of the whole blob, which the
//! standby checks after rebuilding it (a delta against a base the standby
//! does not hold rebuilds a wrong blob).

/// A zero run shorter than this stays inside the literal: a new pair
/// costs 8 bytes of lengths.
const MIN_ZERO_RUN: usize = 8;

/// `blob` as a delta against `base`, or `None` when it must ship raw: the
/// lengths differ, or the delta would not be smaller.
pub fn encode(blob: &[u8], base: &[u8]) -> Option<Vec<u8>> {
    if blob.len() != base.len() {
        return None;
    }
    let mut out = Vec::new();
    let mut pos = 0;
    let differs = |i: usize| blob[i] != base[i];
    while pos < blob.len() {
        let start = pos;
        while pos < blob.len() && !differs(pos) {
            pos += 1;
        }
        let zeros = pos - start;
        if pos == blob.len() {
            break;
        }
        // A literal ends at the first zero run of MIN_ZERO_RUN or more.
        let lit = pos;
        let mut same = 0;
        while pos < blob.len() && same < MIN_ZERO_RUN {
            same = if differs(pos) { 0 } else { same + 1 };
            pos += 1;
        }
        pos -= same;
        out.extend_from_slice(&u32::try_from(zeros).ok()?.to_le_bytes());
        out.extend_from_slice(&u32::try_from(pos - lit).ok()?.to_le_bytes());
        out.extend(
            blob[lit..pos]
                .iter()
                .zip(&base[lit..pos])
                .map(|(a, b)| a ^ b),
        );
    }
    (out.len() < blob.len()).then_some(out)
}

/// The blob `delta` ([`encode`]) rebuilds from `base`. An encoding that
/// runs past the base, or is cut inside a pair, is an error.
pub fn decode(delta: &[u8], base: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    let (mut at, mut pos) = (0usize, 0usize);
    let u32_at = |at: usize| -> Result<usize, String> {
        delta
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")) as usize)
            .ok_or_else(|| format!("device-state delta cut inside a pair at byte {at}"))
    };
    while at < delta.len() {
        let (zeros, n) = (u32_at(at)?, u32_at(at + 4)?);
        at += 8;
        pos += zeros;
        let lit = delta
            .get(at..at + n)
            .ok_or_else(|| format!("device-state delta: literal of {n} bytes cut at byte {at}"))?;
        let dst = out.get_mut(pos..pos + n).ok_or_else(|| {
            format!(
                "device-state delta: bytes {pos}..{} past the base's {}",
                pos + n,
                base.len()
            )
        })?;
        dst.iter_mut().zip(lit).for_each(|(d, x)| *d ^= x);
        (at, pos) = (at + n, pos + n);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: u32, n: usize) -> Vec<u8> {
        let mut x = seed;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (x >> 16) as u8
            })
            .collect()
    }

    #[test]
    fn rebuilds_the_blob_for_any_change_pattern() {
        let base = lcg(1, 4096);
        for seed in 0..200u32 {
            let mut blob = base.clone();
            let noise = lcg(seed, 64);
            // Up to 8 changed spans at pseudo-random places and lengths.
            for k in 0..(seed % 9) as usize {
                let at = noise[k * 2] as usize * 16 % blob.len();
                let len = 1 + noise[k * 2 + 1] as usize % 40;
                for b in blob.iter_mut().skip(at).take(len) {
                    *b ^= 0xa5;
                }
            }
            match encode(&blob, &base) {
                Some(d) => assert_eq!(decode(&d, &base).unwrap(), blob, "seed {seed}"),
                None => panic!("seed {seed}: a sparse change must encode smaller"),
            }
        }
    }

    #[test]
    fn unchanged_is_empty_and_edges_round_trip() {
        let base = lcg(2, 100);
        assert_eq!(encode(&base, &base), Some(Vec::new()));
        for at in [0, 1, 50, 98, 99] {
            let mut blob = base.clone();
            blob[at] ^= 1;
            let d = encode(&blob, &base).unwrap();
            assert_eq!(d.len(), 9, "one pair and one byte at {at}");
            assert_eq!(decode(&d, &base).unwrap(), blob);
        }
    }

    #[test]
    fn raw_when_lengths_differ_or_nothing_is_saved() {
        let base = lcg(3, 64);
        assert_eq!(encode(&base[..63], &base), None);
        let other = lcg(4, 64);
        assert_eq!(encode(&other, &base), None, "all bytes differ");
    }

    #[test]
    fn a_wrong_base_rebuilds_a_wrong_blob_and_bad_encodings_are_errors() {
        let (base, wrong) = (lcg(5, 256), lcg(6, 256));
        let mut blob = base.clone();
        blob[10] ^= 0xff;
        let d = encode(&blob, &base).unwrap();
        assert_ne!(decode(&d, &wrong).unwrap(), blob);
        assert!(
            decode(&d[..5], &base)
                .unwrap_err()
                .contains("cut inside a pair")
        );
        assert!(decode(&d[..8], &base).unwrap_err().contains("literal"));
        let mut past = d.clone();
        past[..4].copy_from_slice(&300u32.to_le_bytes());
        assert!(decode(&past, &base).unwrap_err().contains("past the base"));
    }
}
