//! Byte strings (arbitrary bytes) carried through this crate's `String` APIs.
//!
//! This is how rnav keeps paths (and argv, env values, git output)
//! byte-exact end to end: one lossless encoding of the raw bytes as a
//! `String`, decoded at every boundary (the filesystem, output, the index,
//! sorting).
//!
//! A path's bytes are the raw bytes on Unix; on Windows the WTF-8 of the
//! UTF-16 name (as Go 1.21+'s syscall.UTF16ToString makes it: an unpaired
//! surrogate becomes its 3-byte WTF-8 form, ED A0..BF xx), which is also
//! what Rust's `OsStr::as_encoded_bytes` holds there. Back to the OS,
//! Windows gets Go's encodeWTF16: the WTF-8 surrogates become their code
//! units again, any other invalid byte U+FFFD.
//!
//! Why a String encoding and not `Vec<u8>`/`OsString` paths: pathrules (Clean,
//! Join, Rel), the gitignore matcher, scopes, symbol addresses, the edit
//! engine and `verify`/`changed` all work on `&str`, and the path code only
//! ever looks at ASCII (`/`, `.`, `\`, `:`). The encoding commutes with
//! all of that, so only the boundaries change.
//!
//! `enc` maps bytes to a String: valid UTF-8 stays as it is, except the 256
//! code points U+10FF00..=U+10FFFF; each byte of an invalid sequence, and
//! each of the four bytes of one of those code points, becomes one code point
//! U+10FF00 + byte (the tail of plane 16, private use: the "markers"). So a
//! marker in an encoded string always stands for one byte, and `dec` is the
//! exact inverse of `enc` for every byte string (the old encoding could not
//! round-trip a name holding U+10FF00..U+10FFFF itself).
//!
//! Where Go's library looks at runes (strings.EqualFold, `%q`, JSON,
//! filepath.Match), decode first (`dec`, `lossy_chars`): an invalid byte is then
//! one RuneError of width 1, as in Go, and a real U+10FFxx is one rune again.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

const BASE: u32 = 0x10FF00;

/// UTF-8 lead byte of every marker (and of every code point U+100000..).
const MARK_LEAD: u8 = 0xF4;

fn push_marked(out: &mut String, bytes: &[u8]) {
    for &c in bytes {
        out.push(char::from_u32(BASE + c as u32).unwrap());
    }
}

/// Whether `c` is one of the code points that `enc` never leaves as itself.
fn reserved(c: char) -> bool {
    (c as u32) >= BASE
}

/// Bytes as a String, losslessly (module doc).
pub fn enc(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) if !b.contains(&MARK_LEAD) => s.to_string(),
        _ => enc_slow(b),
    }
}

fn enc_slow(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len() + 8);
    let mut rest = b;
    let push_valid = |out: &mut String, s: &str| {
        if !s.as_bytes().contains(&MARK_LEAD) {
            out.push_str(s);
            return;
        }
        let mut buf = [0u8; 4];
        for c in s.chars() {
            if reserved(c) {
                push_marked(out, c.encode_utf8(&mut buf).as_bytes());
            } else {
                out.push(c);
            }
        }
    };
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                push_valid(&mut out, s);
                break;
            }
            Err(e) => {
                let good = e.valid_up_to();
                push_valid(&mut out, std::str::from_utf8(&rest[..good]).unwrap());
                let bad = e.error_len().unwrap_or(rest.len() - good);
                push_marked(&mut out, &rest[good..good + bad]);
                rest = &rest[good + bad..];
            }
        }
    }
    out
}

/// Whether `s` (an `enc` string) may hold markers: false means its bytes are
/// the raw bytes already.
#[inline]
pub fn plain(s: &str) -> bool {
    !s.as_bytes().contains(&MARK_LEAD)
}

/// The raw bytes of a String made by `enc`.
pub fn dec(s: &str) -> Cow<'_, [u8]> {
    if plain(s) {
        return Cow::Borrowed(s.as_bytes());
    }
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0u8; 4];
    for c in s.chars() {
        if reserved(c) {
            out.push((c as u32 - BASE) as u8);
        } else {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
    Cow::Owned(out)
}

/// Appends the raw bytes of `s` to `out` (output buffers).
pub fn put(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&dec(s));
}

/// Bytewise comparison of the raw bytes of two `enc` strings.
///
/// Both strings agree up to their first differing byte `i`, and so does the
/// character holding it, which starts at the same place `s` (at most 3 bytes
/// before `i`) in each. If neither character at `s` is a marker, the raw
/// bytes of the two strings agree up to there too and then differ exactly as the
/// encoded ones do; a marker (lead byte 0xF4) anywhere in `i-3..=i` sends the
/// comparison to the decoded bytes instead.
pub fn cmp(a: &str, b: &str) -> Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let i = x.iter().zip(y).take_while(|(p, q)| p == q).count();
    let lo = i.saturating_sub(3);
    let near = |v: &[u8]| v[lo.min(v.len())..(i + 1).min(v.len())].contains(&MARK_LEAD);
    if near(x) || near(y) {
        return dec(a).cmp(&dec(b));
    }
    x[i..].cmp(&y[i..])
}

/// The runes Go's `for range` would see in `s`'s bytes: each byte of an
/// invalid sequence one U+FFFD.
pub fn lossy_chars(s: &str) -> impl Iterator<Item = char> + '_ {
    let b = dec(s);
    let mut i = 0;
    std::iter::from_fn(move || {
        if i >= b.len() {
            return None;
        }
        let (r, n) = crate::textutil::decode_rune(&b[i..]);
        i += n;
        Some(r.unwrap_or('\u{FFFD}'))
    })
}

/// The OS path for an `enc` string: the raw bytes on Unix; on Windows Go's
/// encodeWTF16 of them (module doc).
pub fn os(s: &str) -> PathBuf {
    PathBuf::from(to_os(s))
}

/// An `enc` string as an OS string (a path, an argument for a child
/// process, an env value).
pub fn to_os(s: &str) -> OsString {
    os_from_bytes(&dec(s))
}

/// Raw bytes as an OS string (module doc).
pub fn os_from_bytes(b: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        OsStr::from_bytes(b).to_os_string()
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&encode_wtf16(b))
    }
}

/// `root` joined with the repo-relative `rel` (an `enc` string).
pub fn join(root: &Path, rel: &str) -> PathBuf {
    if plain(rel) {
        return root.join(rel);
    }
    root.join(os(rel))
}

/// An OS string's bytes, `enc`oded: the raw bytes on Unix, the WTF-8
/// bytes on Windows (module doc).
pub fn from_os(s: &OsStr) -> String {
    if let Some(t) = s.to_str() {
        if plain(t) {
            return t.to_string();
        }
    }
    enc(&os_bytes(s))
}

/// An OS string's raw bytes (module doc).
pub fn os_bytes(s: &OsStr) -> Cow<'_, [u8]> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Cow::Borrowed(s.as_bytes())
    }
    #[cfg(windows)]
    {
        // Rust's OsStr is WTF-8 on Windows, as Go's decodeWTF16 writes it
        // (an unpaired surrogate as its 3-byte form; pairs joined).
        Cow::Borrowed(s.as_encoded_bytes())
    }
}

/// A path's bytes, `enc`oded (`from_os` on a Path).
pub fn from_path(p: &Path) -> String {
    from_os(p.as_os_str())
}

/// As Go's syscall.encodeWTF16: raw bytes to UTF-16 for a Windows call. A
/// WTF-8 surrogate (ED A0..BF 80..BF) becomes that code unit, any other invalid
/// byte U+FFFD. Exposed on every host for the unit tests.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn encode_wtf16(b: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let (r, n) = crate::textutil::decode_rune(&b[i..]);
        match r {
            Some(c) => {
                let mut u = [0u16; 2];
                out.extend_from_slice(c.encode_utf16(&mut u));
                i += n;
            }
            None => {
                let sc = &b[i..];
                if sc.len() >= 3 && sc[0] == 0xED && (0xA0..=0xBF).contains(&sc[1]) && (0x80..=0xBF).contains(&sc[2]) {
                    let r = ((sc[0] as u16 & 0x0F) << 12) | ((sc[1] as u16 & 0x3F) << 6) | (sc[2] as u16 & 0x3F);
                    out.push(r);
                    i += 3;
                } else {
                    out.push(0xFFFD);
                    i += 1;
                }
            }
        }
    }
    out
}

/// As Go's syscall.decodeWTF16: UTF-16 from a Windows call to raw bytes.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn decode_wtf16(s: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let r = s[i];
        if !(0xD800..0xE000).contains(&r) {
            let mut buf = [0u8; 4];
            out.extend_from_slice(char::from_u32(r as u32).unwrap().encode_utf8(&mut buf).as_bytes());
        } else if r < 0xDC00 && i + 1 < s.len() && (0xDC00..0xE000).contains(&s[i + 1]) {
            let c = 0x10000 + (((r as u32) - 0xD800) << 10) + ((s[i + 1] as u32) - 0xDC00);
            let mut buf = [0u8; 4];
            out.extend_from_slice(char::from_u32(c).unwrap().encode_utf8(&mut buf).as_bytes());
            i += 1;
        } else {
            out.extend_from_slice(&[0xE0 | (r >> 12) as u8, 0x80 | ((r >> 6) as u8 & 0x3F), 0x80 | (r as u8 & 0x3F)]);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let cases: Vec<Vec<u8>> = vec![
            b"plain/path.go".to_vec(),
            b"a\xffb".to_vec(),
            b"\xc3".to_vec(),
            b"\xe2\x82".to_vec(),
            b"ok\xc3\xa9\xfe\xfd/x".to_vec(),
            b"".to_vec(),
            // The reserved range itself, valid UTF-8: U+10FF00, U+10FFFF.
            "x\u{10FF00}y\u{10FFFF}".as_bytes().to_vec(),
            // ... next to invalid bytes and a truncated F4 sequence.
            [&b"\xf4\x8f"[..], "\u{10FF41}".as_bytes(), b"\xff", "\u{10FEFF}\u{100000}".as_bytes()].concat(),
            // WTF-8 surrogates (Windows names).
            b"\xed\xa0\x80z\xed\xbf\xbf".to_vec(),
        ];
        for b in &cases {
            let s = enc(b);
            assert_eq!(&*dec(&s), &b[..], "{b:?}");
        }
        // Injective on every 1- and 2-byte string, and on F4-led 4-byte ones.
        let mut seen = std::collections::HashSet::new();
        for a in 0..=255u8 {
            assert_eq!(&*dec(&enc(&[a])), &[a]);
            for b in 0..=255u8 {
                let s = enc(&[a, b]);
                assert_eq!(&*dec(&s), &[a, b]);
                assert!(seen.insert(s));
            }
        }
        for c in 0x80..=0xBFu8 {
            for d in 0x80..=0xBFu8 {
                let v = [0xF4, 0x8F, c, d];
                assert_eq!(&*dec(&enc(&v)), &v);
            }
        }
        assert!(cmp(&enc(b"a\x80"), &enc("a\u{e9}".as_bytes())) == Ordering::Less);
        assert!(cmp(&enc(b"a\xff"), &enc("a\u{e9}".as_bytes())) == Ordering::Greater);
        assert!(cmp(&enc("\u{10FFFF}".as_bytes()), &enc(b"\xf5")) == Ordering::Less);
        // cmp agrees with the bytewise order on every pair of a mixed set.
        let set: Vec<Vec<u8>> = [
            &b""[..],
            b"a",
            b"a/b",
            b"a-b",
            b"\x80",
            b"\xc3",
            b"\xc3\xa9",
            b"\xf4",
            b"\xf4\x8f\xbd\x81",
            b"\xf4\x8f\xbd",
            b"\xf4\x80\x80\x80",
            b"\xf4\x8f\xbf\xbf",
            b"\xf5",
            b"\xff",
            b"z",
            b"zz\xff",
            b"zz\xf4\x8f\xbd\x81x",
            b"zz\xf4\x8f\xbd\x82",
            b"zz\xe2\x82",
            b"zz\xe2\x82\xac",
            b"\xed\xa0\x80",
            b"\xef\xbf\xbd",
        ]
        .iter()
        .map(|v| v.to_vec())
        .collect();
        for p in &set {
            for q in &set {
                assert_eq!(cmp(&enc(p), &enc(q)), p.cmp(q), "{p:?} vs {q:?}");
            }
        }
    }

    /// Random strings over the bytes that make markers, partial sequences
    /// and real characters: enc/dec round-trip, cmp is the bytewise order.
    #[test]
    fn random_pairs() {
        const AB: &[u8] = &[b'a', b'/', 0x80, 0x8f, 0xbd, 0xbf, 0xa0, 0xa9, 0xc3, 0xe2, 0xed, 0xf4, 0xf5, 0xff];
        let mut seed: u64 = 0x9e3779b97f4a7c15;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        let gen =
            |next: &mut dyn FnMut() -> usize| -> Vec<u8> { (0..next() % 7).map(|_| AB[next() % AB.len()]).collect() };
        for _ in 0..50_000 {
            let (p, q) = (gen(&mut next), gen(&mut next));
            let (ep, eq) = (enc(&p), enc(&q));
            assert_eq!(&*dec(&ep), &p[..]);
            assert_eq!(cmp(&ep, &eq), p.cmp(&q), "{p:?} vs {q:?}");
            assert_eq!(ep == eq, p == q);
        }
    }

    #[test]
    fn lossy_runes() {
        let s = enc(&[&b"a\xff"[..], "\u{10FF00}".as_bytes(), b"\xe2\x82"].concat());
        assert_eq!(lossy_chars(&s).collect::<String>(), "a\u{FFFD}\u{10FF00}\u{FFFD}\u{FFFD}");
    }

    #[test]
    fn wtf16() {
        // The cases of Go's syscall wtf8 tests: lone surrogates round-trip, pairs join.
        let w: Vec<u16> = vec![0x61, 0xD800, 0x62, 0xDC00, 0xD83D, 0xDE00, 0xDFFF];
        let b = decode_wtf16(&w);
        assert_eq!(b, [&b"a\xed\xa0\x80b\xed\xb0\x80"[..], "\u{1F600}".as_bytes(), b"\xed\xbf\xbf"].concat());
        assert_eq!(encode_wtf16(&b), w);
        assert_eq!(encode_wtf16(b"a\xffb"), vec![0x61, 0xFFFD, 0x62]);
        // Two WTF-8 halves of a pair encode to the pair's units.
        assert_eq!(encode_wtf16(b"\xed\xa0\xbd\xed\xb8\x80"), vec![0xD83D, 0xDE00]);
    }
}
