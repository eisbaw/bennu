//! CRC-32C (Castagnoli): reflected polynomial 0x82F63B78, initial value
//! and final XOR 0xFFFFFFFF; check value of `123456789` is 0xE3069283.
//! The checkpoint batch checksum (`bennu-rig` `delta.rs`): x86-64's SSE4.2
//! `crc32` instruction, 8 bytes per step (several GB/s), where the CPU has
//! it; else a byte-wise table. The transaction protocol keeps CRC-32
//! ([`crate::crc32`]): it is in the guest's wire format.

const POLY: u32 = 0x82F6_3B78;

/// The CRC of each byte value: the bitwise algorithm, run once per entry.
const TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { (c >> 1) ^ POLY } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

#[derive(Debug, Clone, Copy)]
pub struct Crc32c(u32);

impl Default for Crc32c {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32c {
    pub fn new() -> Self {
        Crc32c(!0)
    }

    pub fn update(&mut self, data: &[u8]) {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("sse4.2") {
            // SAFETY: the CPU has SSE4.2, checked just above.
            self.0 = unsafe { update_sse42(self.0, data) };
            return;
        }
        self.0 = update_table(self.0, data);
    }

    pub fn finish(self) -> u32 {
        !self.0
    }
}

pub fn crc32c(data: &[u8]) -> u32 {
    let mut c = Crc32c::new();
    c.update(data);
    c.finish()
}

fn update_table(mut c: u32, data: &[u8]) -> u32 {
    for &b in data {
        c = TABLE[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8);
    }
    c
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.2")]
fn update_sse42(c: u32, data: &[u8]) -> u32 {
    use std::arch::x86_64::{_mm_crc32_u8, _mm_crc32_u64};
    let (words, rest) = data.as_chunks::<8>();
    let mut c64 = u64::from(c);
    for w in words {
        c64 = _mm_crc32_u64(c64, u64::from_le_bytes(*w));
    }
    // The instruction leaves the CRC in the low 32 bits.
    let mut c = c64 as u32;
    for &b in rest {
        c = _mm_crc32_u8(c, b);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
        assert_eq!(crc32c(b""), 0);
    }

    /// The instruction path equals the table at every length and split
    /// (tails of 0..7 bytes, unaligned starts).
    #[test]
    fn hardware_and_table_agree() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 31 + 7) as u8).collect();
        for len in [0, 1, 7, 8, 9, 63, 64, 65, 999, 1000] {
            for start in [0, 1, 3] {
                let s = &data[start.min(len)..len];
                let table = !update_table(!0, s);
                assert_eq!(crc32c(s), table, "len {len} start {start}");
                let mut split = Crc32c::new();
                split.update(&s[..s.len() / 3]);
                split.update(&s[s.len() / 3..]);
                assert_eq!(split.finish(), table, "split, len {len} start {start}");
            }
        }
    }
}
