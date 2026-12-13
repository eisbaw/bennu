//! A test-only marker page, shared by the guest (`bennu_marker=1`) and the
//! rig: not part of the wire protocol, but this is the one crate both link.
//!
//! The guest fills one page of its own with [`BOOT`] before it says it
//! listens, and with [`HIT`] on the first connection it accepts; nothing
//! else ever writes that page, so it changes in exactly one epoch. The rig
//! finds it in the guest's RAM file as the one page equal to
//! [`page`]`(BOOT)`. A whole page of one repeated word does not occur by
//! chance, and the guest binary holds each constant once, not a page of it.

/// Guest page size.
pub const PAGE: usize = 4096;
/// Written at boot.
pub const BOOT: u64 = 0x4b4d_5f53_554d_4552;
/// Written on the first accepted connection.
pub const HIT: u64 = 0x5449_485f_4b52_414d;

/// A page holding `word` over and over (little endian). Pure.
pub fn page(word: u64) -> [u8; PAGE] {
    let mut p = [0u8; PAGE];
    for w in p.as_chunks_mut::<8>().0 {
        *w = word.to_le_bytes();
    }
    p
}

/// Byte offsets of the pages of `ram` equal to `page(word)`. Pure.
pub fn find(ram: &[u8], word: u64) -> Vec<u64> {
    let want = page(word);
    ram.as_chunks::<PAGE>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, p)| **p == want)
        .map(|(i, _)| (i * PAGE) as u64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_whole_marker_pages() {
        let mut ram = vec![0u8; 4 * PAGE];
        ram[2 * PAGE..3 * PAGE].copy_from_slice(&page(BOOT));
        // One word of the pattern is not a marker page.
        ram[PAGE..PAGE + 8].copy_from_slice(&BOOT.to_le_bytes());
        assert_eq!(find(&ram, BOOT), [2 * PAGE as u64]);
        assert!(find(&ram, HIT).is_empty());
        ram[2 * PAGE + 100] ^= 1;
        assert!(find(&ram, BOOT).is_empty());
    }
}
