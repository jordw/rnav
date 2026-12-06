//! Ports of the ExtractTrigrams tests of internal/codeindex/store
//! (index_test.go, trigram_dedup_test.go). Map: rust/GO-TESTS-index-C.md.

use super::*;
use crate::index::{build_postings, IntMap};
use std::collections::HashSet;

fn extract(data: &[u8]) -> Vec<u32> {
    let mut seen = vec![0u8; BITSET_BYTES];
    let mut dirty = Vec::new();
    extract_trigrams(data, &mut seen, &mut dirty)
}

fn lower(b: u8) -> u8 {
    b.to_ascii_lowercase()
}

/// dupExtractTrigrams: ExtractTrigrams before the dedup fix, which pushed a
/// bitset byte once per newly set bit and emitted all its bits each time
/// (up to 8 copies of a trigram). The reference the postings must match.
fn dup_extract(data: &[u8]) -> Vec<u32> {
    if data.len() < 3 {
        return Vec::new();
    }
    let mut seen = vec![0u8; BITSET_BYTES];
    let mut dirty = Vec::new();
    for w in data.windows(3) {
        let t = (lower(w[0]) as u32) << 16 | (lower(w[1]) as u32) << 8 | lower(w[2]) as u32;
        let (idx, bit) = ((t / 8) as usize, 1u8 << (t % 8));
        if seen[idx] & bit == 0 {
            seen[idx] |= bit;
            dirty.push(idx);
        }
    }
    let mut out = Vec::new();
    for idx in dirty {
        let mut b = seen[idx];
        while b != 0 {
            out.push(idx as u32 * 8 + b.trailing_zeros());
            b &= b - 1;
        }
    }
    out
}

/// trigramCorpus: Go used its own Go source; this uses the Rust sources of
/// the workspace's crates, plus inputs that pack many trigrams into one
/// bitset byte and 64 KiB of fixed pseudo-random bytes.
fn corpus() -> Vec<Vec<u8>> {
    fn walk(dir: &std::path::Path, out: &mut Vec<Vec<u8>>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut ents: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        ents.sort();
        for p in ents {
            if p.is_dir() {
                if !p.ends_with("target") {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|e| e == "rs") {
                if let Ok(b) = std::fs::read(&p) {
                    out.push(b);
                }
            }
        }
    }
    let mut docs = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), &mut docs);
    assert!(docs.len() > 20, "empty corpus");
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let random: Vec<u8> = (0..64 << 10)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    docs.push(b"abaabbabcabdabeabfabgabh ABAABBABC".to_vec());
    docs.push(b"xx".to_vec());
    docs.push(b"xxx".to_vec());
    docs.push(b"aaaa".repeat(100));
    docs.push(random);
    docs
}

#[test]
fn extract_trigrams_counts() {
    for (input, want) in [("", 0), ("ab", 0), ("abc", 1), ("hello", 3), ("aaaa", 1)] {
        assert_eq!(extract(input.as_bytes()).len(), want, "{input:?}");
    }
}

#[test]
fn extract_trigrams_deterministic() {
    let data = b"func main() { fmt.Println(\"hello world\") }";
    assert_eq!(extract(data), extract(data));
}

/// The scratch bitset is left clean: a reused one gives the same answer.
#[test]
fn extract_trigrams_reuses_its_bitset() {
    let mut seen = vec![0u8; BITSET_BYTES];
    let mut dirty = Vec::new();
    let a = extract_trigrams(b"Hello, World", &mut seen, &mut dirty);
    assert!(seen.iter().all(|&b| b == 0));
    assert_eq!(extract_trigrams(b"Hello, World", &mut seen, &mut dirty), a);
}

#[test]
fn extract_trigrams_no_duplicates() {
    for (i, doc) in corpus().iter().enumerate() {
        let want: HashSet<u32> = doc
            .windows(3)
            .map(|w| (lower(w[0]) as u32) << 16 | (lower(w[1]) as u32) << 8 | lower(w[2]) as u32)
            .collect();
        let mut seen = HashSet::new();
        for t in extract(doc) {
            assert!(seen.insert(t), "doc {i}: trigram {t:06x} emitted twice");
            assert!(want.contains(&t), "doc {i}: trigram {t:06x} not in the input");
        }
        assert_eq!(seen.len(), want.len(), "doc {i}");
    }
}

/// The index built from deduplicated extraction is byte-identical to the one
/// the duplicate-emitting extraction built.
#[test]
fn extract_trigrams_postings_unchanged() {
    let docs = corpus();
    let build = |f: fn(&[u8]) -> Vec<u32>| {
        let mut m: IntMap<u32, Vec<u32>> = IntMap::default();
        for (id, doc) in docs.iter().enumerate() {
            for t in f(doc) {
                m.entry(t).or_default().push(id as u32);
            }
        }
        let (p, e) = build_postings(m);
        (p, e.into_iter().map(|e| (e.tri, e.count, e.offset)).collect::<Vec<_>>())
    };
    let (got_p, got_e) = build(extract);
    let (want_p, want_e) = build(dup_extract);
    assert!(got_p == want_p, "postings differ");
    assert_eq!(got_e, want_e);
}
