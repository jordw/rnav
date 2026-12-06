//! Go's bytes package pieces the edit path uses (SIMD substring search via
//! memchr, as Go's are vectorised).

/// bytes.Contains.
pub fn contains(hay: &[u8], needle: &[u8]) -> bool {
    index(hay, needle).is_some()
}

/// bytes.Index.
pub fn index(hay: &[u8], needle: &[u8]) -> Option<usize> {
    memchr::memmem::find(hay, needle)
}

/// bytes.ReplaceAll for a non-empty old.
pub fn replace_all(s: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut off = 0;
    while let Some(i) = index(&s[off..], old) {
        out.extend_from_slice(&s[off..off + i]);
        out.extend_from_slice(new);
        off += i + old.len();
    }
    out.extend_from_slice(&s[off..]);
    out
}

/// bytes.Count for a non-empty sep.
pub fn count(s: &[u8], sep: &[u8]) -> usize {
    if sep.len() == 1 {
        return memchr::memchr_iter(sep[0], s).count();
    }
    memchr::memmem::find_iter(s, sep).count()
}
