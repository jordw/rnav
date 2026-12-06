//! Go strings (arbitrary bytes) carried through this crate's `String` APIs.
//!
//! Go keeps paths, argv and git output as bytes; `verify` and `changed` must
//! print them back exactly, and run them through `gopath` (Join, Rel, Clean),
//! which works on `&str`. `enc` maps bytes to a String losslessly: valid
//! UTF-8 stays as it is, and each byte of an invalid sequence becomes one
//! code point in U+10FF00..=U+10FFFF (the tail of plane 16, private use).
//! `gopath` only looks at ASCII (`/`, `.`, `\`, `:`), so the mapping commutes
//! with it; `dec` turns the result back into Go's bytes for output and for
//! the filesystem.
//!
//! A real name that contains one of those 256 code points would decode to the
//! wrong bytes. They are unassigned private-use characters; no list or test
//! contains one.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::path::PathBuf;

const BASE: u32 = 0x10FF00;

/// Bytes as a String, invalid UTF-8 kept byte for byte (module doc).
pub fn enc(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let mut out = String::with_capacity(b.len() + 8);
            let mut rest = b;
            while !rest.is_empty() {
                match std::str::from_utf8(rest) {
                    Ok(s) => {
                        out.push_str(s);
                        break;
                    }
                    Err(e) => {
                        let good = e.valid_up_to();
                        out.push_str(std::str::from_utf8(&rest[..good]).unwrap());
                        let bad = e.error_len().unwrap_or(rest.len() - good);
                        for &c in &rest[good..good + bad] {
                            out.push(char::from_u32(BASE + c as u32).unwrap());
                        }
                        rest = &rest[good + bad..];
                    }
                }
            }
            out
        }
    }
}

fn is_marker(c: char) -> bool {
    (c as u32) >= BASE
}

/// Go's bytes for a String made by `enc`.
pub fn dec(s: &str) -> Cow<'_, [u8]> {
    if !s.chars().any(is_marker) {
        return Cow::Borrowed(s.as_bytes());
    }
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0u8; 4];
    for c in s.chars() {
        if is_marker(c) {
            out.push((c as u32 - BASE) as u8);
        } else {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
    Cow::Owned(out)
}

/// Go's string comparison (bytewise) of two `enc` strings.
pub fn cmp(a: &str, b: &str) -> Ordering {
    dec(a).cmp(&dec(b))
}

/// The OS path for an `enc` string (the raw bytes on Unix).
pub fn os(s: &str) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(&dec(s)))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(s)
    }
}

/// An OS string as Go sees it, `enc`oded: the raw bytes on Unix; on Windows
/// WTF-16 decoded with U+FFFD for unpaired surrogates, as Go does.
pub fn from_os(s: &std::ffi::OsStr) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        enc(s.as_bytes())
    }
    #[cfg(not(unix))]
    {
        s.to_string_lossy().into_owned()
    }
}

/// An `enc` string as an argument for a child process.
pub fn to_os(s: &str) -> std::ffi::OsString {
    os(s).into_os_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for b in [&b"plain/path.go"[..], b"a\xffb", b"\xc3", b"\xe2\x82", b"ok\xc3\xa9\xfe\xfd/x", b""] {
            let s = enc(b);
            assert_eq!(&*dec(&s), b);
        }
        assert!(cmp(&enc(b"a\x80"), &enc("a\u{e9}".as_bytes())) == Ordering::Less);
        assert!(cmp(&enc(b"a\xff"), &enc("a\u{e9}".as_bytes())) == Ordering::Greater);
    }
}
