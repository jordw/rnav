//! Port of internal/codeindex/store's per-file `ExtractTrigrams` (2 MiB
//! bitset, ASCII case-folded). `BuildPostings` lives in index.rs.

pub const BITSET_BYTES: usize = (1 << 24) / 8;

/// Unique trigrams of `data` (ASCII-lowercased), as u32 = b0<<16|b1<<8|b2,
/// in the same order Go produces them (bitset byte order of first touch).
pub fn extract_trigrams(data: &[u8], seen: &mut [u8], dirty: &mut Vec<u32>) -> Vec<u32> {
    if data.len() < 3 {
        return Vec::new();
    }
    dirty.clear();
    #[inline(always)]
    fn fold(b: u8) -> u8 {
        if b.is_ascii_uppercase() {
            b | 0x20
        } else {
            b
        }
    }
    let mut b0 = fold(data[0]) as u32;
    let mut b1 = fold(data[1]) as u32;
    for &c in &data[2..] {
        let b2 = fold(c) as u32;
        let t = b0 << 16 | b1 << 8 | b2;
        let idx = (t >> 3) as usize;
        let bit = 1u8 << (t & 7);
        // SAFETY-free: idx < 2^21 == seen.len()
        let s = &mut seen[idx];
        if *s & bit == 0 {
            if *s == 0 {
                // Go appends idx once per newly-set bit (so an idx can repeat);
                // we record each byte once — same output set, fewer pushes.
                dirty.push(idx as u32);
            }
            *s |= bit;
        }
        b0 = b1;
        b1 = b2;
    }
    let mut out = Vec::with_capacity(dirty.len() * 2);
    for &idx in dirty.iter() {
        let mut b = seen[idx as usize];
        while b != 0 {
            let tz = b.trailing_zeros();
            out.push(idx * 8 + tz);
            b &= b - 1;
        }
        seen[idx as usize] = 0;
    }
    out
}

#[cfg(test)]
#[path = "trigram/gotests_trigram.rs"]
mod gotests_trigram;
