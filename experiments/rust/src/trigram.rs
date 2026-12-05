//! Port of the cold-index core in internal/codeindex/store: per-file
//! `ExtractTrigrams` (2 MiB bitset, ASCII case-folded) and `BuildPostings`
//! (sorted trigram table, delta-varint posting lists).
//!
//! Two inversion strategies, both also implemented in Go in _gobench so the
//! language and the algorithm can be told apart:
//!   * `invert_map`      — what rnav does today: map[trigram][]fileID, then sort keys.
//!   * `invert_counting` — two-pass counting sort into one flat array; no hashing,
//!                          ids come out sorted because files are visited in id order.

use std::collections::HashMap;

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
        if b.is_ascii_uppercase() { b | 0x20 } else { b }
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub tri: u32,
    pub count: u32,
    pub offset: u64,
}

fn write_varint(buf: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        buf.push(v as u8 | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

fn encode_list(post: &mut Vec<u8>, ids: &[u32]) {
    let mut prev = 0u32;
    for &id in ids {
        write_varint(post, id.wrapping_sub(prev));
        prev = id;
    }
}

/// rnav's current algorithm: hash map of posting vectors.
pub fn invert_map(per_file: &[Vec<u32>]) -> (Vec<u8>, Vec<Entry>) {
    let mut m: HashMap<u32, Vec<u32>> = HashMap::new();
    for (id, tris) in per_file.iter().enumerate() {
        for &t in tris {
            m.entry(t).or_default().push(id as u32);
        }
    }
    let mut keys: Vec<u32> = m.keys().copied().collect();
    keys.sort_unstable();
    let mut post = Vec::new();
    let mut entries = Vec::with_capacity(keys.len());
    for t in keys {
        let ids = m.get_mut(&t).unwrap();
        ids.sort_unstable();
        ids.dedup();
        let offset = post.len() as u64;
        encode_list(&mut post, ids);
        entries.push(Entry { tri: t, count: ids.len() as u32, offset });
    }
    (post, entries)
}

/// Counting sort: count per trigram, prefix-sum, scatter ids (already sorted).
pub fn invert_counting(per_file: &[Vec<u32>]) -> (Vec<u8>, Vec<Entry>) {
    let mut counts = vec![0u32; 1 << 24];
    let mut total = 0usize;
    for tris in per_file {
        total += tris.len();
        for &t in tris {
            counts[t as usize] += 1;
        }
    }
    // starts[t] = first slot of t; reuse counts as the write cursor.
    let mut starts = vec![0u32; (1 << 24) + 1];
    let mut acc = 0u32;
    for t in 0..(1 << 24) {
        starts[t] = acc;
        acc += counts[t];
    }
    starts[1 << 24] = acc;
    let mut flat = vec![0u32; total];
    let mut cur = starts.clone();
    for (id, tris) in per_file.iter().enumerate() {
        for &t in tris {
            let c = &mut cur[t as usize];
            flat[*c as usize] = id as u32;
            *c += 1;
        }
    }
    let mut post = Vec::with_capacity(total + total / 4);
    let mut entries = Vec::new();
    for t in 0..(1 << 24) {
        let (a, b) = (starts[t] as usize, starts[t + 1] as usize);
        if a == b {
            continue;
        }
        let offset = post.len() as u64;
        encode_list(&mut post, &flat[a..b]);
        entries.push(Entry { tri: t as u32, count: (b - a) as u32, offset });
    }
    (post, entries)
}

/// FNV-1a over postings and entries: equal digests == byte-identical index core.
pub fn digest(post: &[u8], entries: &[Entry]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut eat = |b: &[u8]| {
        for &x in b {
            h ^= x as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    eat(post);
    for e in entries {
        eat(&e.tri.to_le_bytes());
        eat(&e.count.to_le_bytes());
        eat(&e.offset.to_le_bytes());
    }
    h
}

pub fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8000)].contains(&0)
}
