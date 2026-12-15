//! Per-file trigram extraction (2 MiB bitset, ASCII case-folded). The
//! postings are built in index.rs.

pub const BITSET_BYTES: usize = (1 << 24) / 8;

// Ordinary trigrams are ASCII-folded and can never start with uppercase I.
// Zero padding distinguishes one-byte names from two-byte names.
pub const SHORT_PREFIX: u32 = (b'I' as u32) << 16;

pub fn short_name(name: &[u8]) -> Option<u32> {
    if !(1..=2).contains(&name.len()) || !name.iter().copied().all(refs::classify::is_ident_byte) {
        return None;
    }
    Some(SHORT_PREFIX | u32::from(name[0]) << 8 | u32::from(name.get(1).copied().unwrap_or(0)))
}

/// Keep the same byte boundaries as refs::name_occurrences. Include comments
/// and strings: classification happens only after a candidate file is read.
pub fn index_keys(data: &[u8], seen: &mut [u8], dirty: &mut Vec<u32>) -> Vec<u32> {
    let mut keys = extract_trigrams(data, seen, dirty);
    let first = keys.len();
    for token in data.split(|&b| !refs::classify::is_ident_byte(b)) {
        if let Some(key) = short_name(token) {
            let slot = &mut seen[key as usize >> 3];
            let bit = 1 << (key & 7);
            if *slot & bit == 0 {
                *slot |= bit;
                keys.push(key);
            }
        }
    }
    for &key in &keys[first..] {
        seen[key as usize >> 3] = 0;
    }
    keys
}

/// Unique trigrams of `data` (ASCII-lowercased), as u32 = b0<<16|b1<<8|b2,
/// in bitset byte order of first touch.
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
                // Record each byte once, on its first set bit.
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
#[path = "trigram/trigram_cases.rs"]
mod trigram_cases;
