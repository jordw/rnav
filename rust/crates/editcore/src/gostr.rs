//! Byte-for-byte ports of the Go standard-library behaviour the replace path
//! prints through: strconv.Quote, strings.TrimSpace, strconv.Atoi,
//! path/filepath.Clean/Rel/Join (Unix), path.Base.
//!
//! Go strings are byte strings, so everything here works on bytes.

/// Go's `unicode.IsPrint`, approximated without Unicode tables: letters,
/// marks, numbers, punctuation, symbols and U+0020. Rust has no general
/// category in std, so this excludes the categories Go excludes that can be
/// listed by range (Cc, Zs/Zl/Zp except ' ', Cf, Co, Cs, noncharacters).
/// Unassigned code points (Cn) are treated as printable here and not by Go:
/// a known, documented gap (SPIKE-editcore.md).
pub fn is_print(r: char) -> bool {
    let c = r as u32;
    if c < 0x20 || (0x7f..0xa0).contains(&c) {
        return false;
    }
    if c == 0x20 {
        return true;
    }
    // Z* other than ASCII space.
    if matches!(c, 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000) {
        return false;
    }
    // Cf (format).
    if matches!(
        c,
        0xad | 0x600..=0x605
            | 0x61c
            | 0x6dd
            | 0x70f
            | 0x890..=0x891
            | 0x8e2
            | 0x180e
            | 0x200b..=0x200f
            | 0x202a..=0x202e
            | 0x2060..=0x2064
            | 0x2066..=0x206f
            | 0xfeff
            | 0xfff9..=0xfffb
            | 0x110bd
            | 0x110cd
            | 0x13430..=0x1343f
            | 0x1bca0..=0x1bca3
            | 0x1d173..=0x1d17a
            | 0xe0001
            | 0xe0020..=0xe007f
    ) {
        return false;
    }
    // Co (private use) and noncharacters.
    if (0xe000..=0xf8ff).contains(&c) || c >= 0xf0000 {
        return false;
    }
    if (0xfdd0..=0xfdef).contains(&c) || (c & 0xfffe) == 0xfffe {
        return false;
    }
    true
}

/// Decode one rune like Go's utf8.DecodeRune: (rune, width); invalid → (None, 1).
pub fn decode_rune(b: &[u8]) -> (Option<char>, usize) {
    if b.is_empty() {
        return (None, 0);
    }
    let n = match b[0] {
        0x00..=0x7f => return (Some(b[0] as char), 1),
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return (None, 1),
    };
    if b.len() < n {
        return (None, 1);
    }
    match std::str::from_utf8(&b[..n]) {
        Ok(s) => (s.chars().next(), n),
        Err(_) => (None, 1),
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Go's strconv.Quote.
pub fn quote(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 2);
    out.push(b'"');
    let mut i = 0;
    while i < s.len() {
        let (r, w) = decode_rune(&s[i..]);
        match r {
            None => {
                out.extend_from_slice(b"\\x");
                out.push(HEX[(s[i] >> 4) as usize]);
                out.push(HEX[(s[i] & 15) as usize]);
            }
            Some(r) => {
                if r == '"' || r == '\\' {
                    out.push(b'\\');
                    out.push(r as u8);
                } else if is_print(r) {
                    out.extend_from_slice(&s[i..i + w]);
                } else {
                    match r {
                        '\x07' => out.extend_from_slice(b"\\a"),
                        '\x08' => out.extend_from_slice(b"\\b"),
                        '\x0c' => out.extend_from_slice(b"\\f"),
                        '\n' => out.extend_from_slice(b"\\n"),
                        '\r' => out.extend_from_slice(b"\\r"),
                        '\t' => out.extend_from_slice(b"\\t"),
                        '\x0b' => out.extend_from_slice(b"\\v"),
                        _ => {
                            let c = r as u32;
                            if c < 0x20 || c == 0x7f {
                                out.extend_from_slice(b"\\x");
                                out.push(HEX[(c >> 4) as usize & 15]);
                                out.push(HEX[c as usize & 15]);
                            } else if c < 0x10000 {
                                out.extend_from_slice(b"\\u");
                                for sh in [12, 8, 4, 0] {
                                    out.push(HEX[(c >> sh) as usize & 15]);
                                }
                            } else {
                                out.extend_from_slice(b"\\U");
                                for sh in [28, 24, 20, 16, 12, 8, 4, 0] {
                                    out.push(HEX[(c >> sh) as usize & 15]);
                                }
                            }
                        }
                    }
                }
            }
        }
        i += w;
    }
    out.push(b'"');
    out
}

fn is_space(r: char) -> bool {
    // unicode.IsSpace: the Latin-1 set plus White_Space, which is what
    // char::is_white_space covers.
    r.is_whitespace()
}

/// Go's strings.TrimSpace.
pub fn trim_space(s: &[u8]) -> &[u8] {
    let mut lo = 0;
    while lo < s.len() {
        let (r, w) = decode_rune(&s[lo..]);
        match r {
            Some(c) if is_space(c) => lo += w,
            _ => break,
        }
    }
    let mut hi = s.len();
    while hi > lo {
        // DecodeLastRune
        let mut st = hi - 1;
        while st > lo && hi - st < 4 && (s[st] & 0xc0) == 0x80 {
            st -= 1;
        }
        let (r, w) = decode_rune(&s[st..hi]);
        let (r, w) = if st + w == hi { (r, w) } else { (None, 1) };
        match r {
            Some(c) if is_space(c) => hi -= w,
            _ => break,
        }
    }
    &s[lo..hi]
}

/// Go's strconv.Atoi (decimal, optional sign, int64 range).
pub fn atoi(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.is_empty() {
        return None;
    }
    let (neg, digits) = match b[0] {
        b'+' => (false, &b[1..]),
        b'-' => (true, &b[1..]),
        _ => (false, b),
    };
    if digits.is_empty() {
        return None;
    }
    let mut n: i128 = 0;
    for &c in digits {
        if !c.is_ascii_digit() {
            return None;
        }
        n = n * 10 + (c - b'0') as i128;
        if n > (i64::MAX as i128) + 1 {
            return None;
        }
    }
    let n = if neg { -n } else { n };
    if n > i64::MAX as i128 || n < i64::MIN as i128 {
        return None;
    }
    Some(n as i64)
}

/// Go's path/filepath.Clean on Unix.
pub fn clean(path: &str) -> String {
    let p = path.as_bytes();
    if p.is_empty() {
        return ".".into();
    }
    let rooted = p[0] == b'/';
    let n = p.len();
    let mut out: Vec<u8> = Vec::with_capacity(n);
    let (mut r, mut dotdot) = (0usize, 0usize);
    if rooted {
        out.push(b'/');
        r = 1;
        dotdot = 1;
    }
    while r < n {
        if p[r] == b'/' {
            r += 1;
        } else if p[r] == b'.' && (r + 1 == n || p[r + 1] == b'/') {
            r += 1;
        } else if p[r] == b'.' && p[r + 1] == b'.' && (r + 2 == n || p[r + 2] == b'/') {
            r += 2;
            if out.len() > dotdot {
                let mut w = out.len() - 1;
                while w > dotdot && out[w] != b'/' {
                    w -= 1;
                }
                out.truncate(w);
            } else if !rooted {
                if !out.is_empty() {
                    out.push(b'/');
                }
                out.extend_from_slice(b"..");
                dotdot = out.len();
            }
        } else {
            if (rooted && out.len() != 1) || (!rooted && !out.is_empty()) {
                out.push(b'/');
            }
            while r < n && p[r] != b'/' {
                out.push(p[r]);
                r += 1;
            }
        }
    }
    if out.is_empty() {
        out.push(b'.');
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Go's path/filepath.Join on Unix.
pub fn join(elems: &[&str]) -> String {
    let parts: Vec<&str> = elems.iter().copied().filter(|e| !e.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    clean(&parts.join("/"))
}

pub fn is_abs(p: &str) -> bool {
    p.starts_with('/')
}

/// Go's path/filepath.Rel on Unix.
pub fn rel(basepath: &str, targpath: &str) -> Option<String> {
    let base = clean(basepath);
    let targ = clean(targpath);
    if targ == base {
        return Some(".".into());
    }
    let base = if base == "." { String::new() } else { base };
    let (bb, tb) = (base.as_bytes(), targ.as_bytes());
    let base_sl = !bb.is_empty() && bb[0] == b'/';
    let targ_sl = !tb.is_empty() && tb[0] == b'/';
    if base_sl != targ_sl {
        return None;
    }
    let (bl, tl) = (bb.len(), tb.len());
    let (mut b0, mut bi, mut t0, mut ti) = (0, 0, 0, 0);
    loop {
        while bi < bl && bb[bi] != b'/' {
            bi += 1;
        }
        while ti < tl && tb[ti] != b'/' {
            ti += 1;
        }
        if tb[t0..ti] != bb[b0..bi] {
            break;
        }
        if bi < bl {
            bi += 1;
        }
        if ti < tl {
            ti += 1;
        }
        b0 = bi;
        t0 = ti;
    }
    if &bb[b0..bi] == b".." {
        return None;
    }
    if b0 != bl {
        let seps = bb[b0..bl].iter().filter(|&&c| c == b'/').count();
        let mut s = String::from("..");
        for _ in 0..seps {
            s.push_str("/..");
        }
        if t0 != tl {
            s.push('/');
            s.push_str(&targ[t0..]);
        }
        return Some(s);
    }
    Some(targ[t0..].to_string())
}

/// Go's path.Base (slash paths).
pub fn base(p: &str) -> &str {
    if p.is_empty() {
        return ".";
    }
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        return "/";
    }
    match t.rfind('/') {
        Some(i) => &t[i + 1..],
        None => t,
    }
}

/// filepath.Dir on Unix.
pub fn dir(p: &str) -> String {
    let i = p.rfind('/').map(|i| i + 1).unwrap_or(0);
    clean(&p[..i])
}

pub fn contains(hay: &[u8], needle: &[u8]) -> bool {
    index(hay, needle).is_some()
}

/// bytes.Index (memchr's SIMD substring search, as Go's is vectorised too).
pub fn index(hay: &[u8], needle: &[u8]) -> Option<usize> {
    memchr::memmem::find(hay, needle)
}

/// bytes.ReplaceAll for non-empty old.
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

pub fn count(s: &[u8], sep: &[u8]) -> usize {
    let mut n = 0;
    let mut off = 0;
    while let Some(i) = index(&s[off..], sep) {
        n += 1;
        off += i + sep.len();
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quote_basic() {
        assert_eq!(quote(b"a\"b\\\n\x01\xff\xe2\x82"), b"\"a\\\"b\\\\\\n\\x01\\xff\\xe2\\x82\"".to_vec());
        assert_eq!(quote("é\u{200b}".as_bytes()), "\"é\\u200b\"".as_bytes().to_vec());
    }
    #[test]
    fn rel_clean() {
        assert_eq!(rel("/a/b", "/a/b/c/d").unwrap(), "c/d");
        assert_eq!(rel("/a/b", "/a/x").unwrap(), "../x");
        assert_eq!(rel("/a/b", "/a/b").unwrap(), ".");
        assert_eq!(clean("./x/../y/"), "y");
        assert_eq!(clean("../../a"), "../../a");
        assert_eq!(atoi("+12"), Some(12));
        assert_eq!(atoi("1a"), None);
        assert_eq!(trim_space(b"  \xc2\xa0x \t"), b"x");
    }
}
